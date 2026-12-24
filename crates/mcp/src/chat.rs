//! A chat turn: one backend, one dispatch at a time, and the person's stop between them.
//!
//! This is the port half of the assistant (ADR 0028, ADR 0186): the panel lives in the shell and
//! this module holds the conversation, the [`ChatBackend`] a model arrives through and the loop that
//! turns one answer into document changes. Nothing here draws and nothing here reaches the document:
//! a turn asks the backend for a reply, a reply that names commands becomes one batch, and the
//! shell — which owns the session a person is looking at — runs that batch through
//! [`engine::Session::agent_batch_in`] at a frame boundary (ADR 0187).
//!
//! Three promises the shape keeps, each with a test:
//!
//! - **One message is one undo entry.** The shell mints one edit scope per turn and every batch of
//!   that turn lands inside it, so `undo` takes the whole answer back in one step and a turn that
//!   dispatched nothing leaves no entry at all.
//! - **The stop is between calls.** A turn asks for at most one reply per frame and dispatches at
//!   most one batch per frame, so a person's stop lands between two calls: the document is exactly
//!   what the last completed batch left, never a command cut in half (a batch is all or nothing).
//! - **A backend that is still thinking is not a blocked frame.** [`ChatBackend::ask`] returns at
//!   once and the answer arrives through [`ChatBackend::take`], which is what lets the blocking HTTP
//!   adapter of ADR 0189 do its work on its own thread without the window waiting for it.
//!
//! The conversation is chat state: it is never serialised into the scene, never enters the history
//! and dies with the tab (ADR 0187 §0052, ADR 0028).
//!
//! Changes when: the turn's promises change, or a second backend kind appears.

use std::collections::VecDeque;
use std::fmt;

use engine::{BatchEffect, BatchReport, BatchStep};
use serde_json::{Value, json};
use text::{Lang, Message};
use thiserror::Error;

use crate::attachment::{AttachmentError, ChatImage, ImageAttachment, MAX_ATTACHMENTS};
use crate::sessions::{Captured, StoredSpeaker, now_millis};
use crate::tools::{Answer, TOOL_BATCH, TOOL_BLUEPRINT_VERIFY};

/// The tool a model calls to make one batch of changes.
///
/// It is [`TOOL_BATCH`]'s id on purpose: one act has one name on both doors, and only its arguments
/// differ. The turn owns the name because the turn is what runs the batch.
pub const BATCH_TOOL: &str = TOOL_BATCH;

/// The tool a model calls to publish the steps it is working through.
pub const CHECKLIST_TOOL: &str = "todo_write";

/// How much of a call's arguments the panel writes on the line that shows the work.
///
/// A read is one small object; the cap is for the one that is not, because a line is read at a
/// glance and the whole argument is in the transcript the model holds.
const TOOL_LINE_CHARS: usize = 120;

/// What a turn answers a batch it has already run in this turn.
///
/// The same steps asked twice in one turn is the model repeating itself, not a second part: a box
/// that landed once does not land again, and saying so is what lets the model speak instead of
/// building a duplicate (X130).
const REPEAT_SENTENCE: &str = "these steps already ran in this turn; nothing was dispatched a second time";

/// The most `command_batch` calls one turn may dispatch (J54).
pub const MAX_BATCHES_PER_TURN: u32 = 4;

/// The most tool calls one turn may make (J54).
pub const MAX_TOOL_CALLS_PER_TURN: u32 = 32;

/// The most consecutive rounds one turn may run without dispatching a batch (J54).
pub const MAX_IDLE_ROUNDS: u32 = 16;

/// The byte budget one chat read result may take in the wire (J54).
///
/// The same 64 KiB bound the session sidecar keeps: a result larger than this is replaced by a
/// readable refusal that asks for a narrower query or a page, so no single answer fills a context.
pub const CHAT_RESULT_BUDGET_BYTES: usize = crate::sessions::MAX_RESULT_BYTES;

/// Replaces an oversized tool result with the sentence that names the budget and the way out.
pub fn bound_result(value: Value) -> Value {
    let text = value.to_string();
    if text.len() <= CHAT_RESULT_BUDGET_BYTES {
        return value;
    }
    json!({
        "error": format!(
            "the tool result is {} bytes, over the {CHAT_RESULT_BUDGET_BYTES}-byte chat budget: narrow the query with filters or paging and call again",
            text.len()
        ),
        "truncated": true,
        "original_bytes": text.len(),
        "limit": CHAT_RESULT_BUDGET_BYTES,
    })
}

/// The same budget for one [`Answer`], leaving a picture block untouched.
pub fn bound_answer(answer: Answer) -> Answer {
    if answer.image().is_some() {
        return answer;
    }
    let text = answer.body().to_string();
    if text.len() <= CHAT_RESULT_BUDGET_BYTES {
        return answer;
    }
    Answer::fail(json!({
        "error": format!(
            "the tool result is {} bytes, over the {CHAT_RESULT_BUDGET_BYTES}-byte chat budget: narrow the query with filters or paging and call again",
            text.len()
        ),
        "truncated": true,
        "original_bytes": text.len(),
        "limit": CHAT_RESULT_BUDGET_BYTES,
    }))
}

/// Who said one line of the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    /// The person at the window.
    Person,
    /// The model.
    Agent,
    /// A tool call the agent made, in the agent's own words for it.
    ///
    /// It exists because a backend that owns the model loop does not answer with a batch of ours:
    /// the process decides which tool to call and calls it over the channel itself, so the panel
    /// can only report what the process said it was doing (ADR 0230). The panel draws it quieter
    /// than a message, because it is work and not speech.
    Tool,
    /// The turn's own report: what a batch did, why it was refused, why the turn stopped.
    ///
    /// It is the shell's voice, so it is a [`Message`] like every other word of the interface.
    Note,
    /// The backend failed: a local timeout, a gateway cut, a refusal or a transport error.
    ///
    /// The panel draws it apart from a work note so a person sees that the answer failed and why
    /// (J45); it ends the turn and never claims a document change.
    Error,
    /// The model's reasoning/thinking, drawn in a separate collapsible block and never sent back as
    /// an assistant answer (J40).
    Reasoning,
}

/// One line of the conversation, in the words the interface draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Who said it.
    pub speaker: Speaker,
    /// What was said.
    pub text: String,
}

/// One tool call as the model made it: the tool it named, the arguments it passed and the id the
/// wire answers it by.
///
/// The id is the wire's and it is what ties an answer to its call when the history goes back. The
/// name decides who answers: [`BATCH_TOOL`] is the turn's, and every other name is a read the door
/// answers with the same functions the tool server uses — so an unknown name comes back as a
/// refusal the model can read instead of an error that ends the turn.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    /// The wire's id for this call, echoed on its answer.
    pub id: String,
    /// The tool the model called.
    pub name: String,
    /// The arguments it passed, as the object the published schema describes.
    pub arguments: Value,
    /// The sentence the call's own arguments could not be read, when they could not.
    ///
    /// A model that mistypes one key is answered with the sentence that names it, in the same turn,
    /// instead of a turn that ends on a transport complaint: the refusal is the model's to fix.
    pub fault: Option<String>,
}

impl ToolCall {
    /// A call with the wire's id, the tool's name and its arguments.
    pub fn new(id: impl Into<String>, name: impl Into<String>, arguments: Value) -> Self {
        Self { id: id.into(), name: name.into(), arguments, fault: None }
    }

    /// The same call, whose arguments could not be read, with the sentence that says why.
    pub fn faulted(mut self, sentence: impl Into<String>) -> Self {
        self.fault = Some(sentence.into());
        self
    }
}

/// One conversation: every line the person reads and every message the wire carries.
///
/// It is owned by the shell, before, during and after a turn, so the backend reads the same history
/// a person does and a stopped turn leaves the words it already said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversation {
    lines: Vec<Line>,
    /// The same conversation as the wire carries it: one message per line, plus the tool calls and
    /// their answers.
    ///
    /// It is kept beside the lines rather than derived from them because a tool call is not a line:
    /// the model's own call and the program's answer to it are two messages that a person reads as
    /// one dim note. Replaying them is what stops a model from planning the same build again — with
    /// the calls dropped, the history says "the program reports **a refusal**" and nothing about
    /// what was asked (X130).
    messages: Vec<Value>,
    /// The live scene the shell hands the model before it asks, empty where the backend reads the
    /// scene itself. It is a system note, not a transcript line: the person never sees it, and it is
    /// replaced for every message instead of growing the history.
    brief: String,
    /// Which drawn line is the answer still arriving, so the words of one streamed answer grow in
    /// place instead of arriving as a label per chunk.
    ///
    /// It is an index and not a flag because a tool line may be drawn between two pieces of text:
    /// the piece after it starts a line of its own, and the one before it keeps the text it had.
    open: Option<usize>,
    /// Which drawn line is the reasoning block still growing in, separate from the spoken answer.
    open_reasoning: Option<usize>,
    /// The images of the last person message, for a backend that speaks its own protocol and reads
    /// only the latest message (J38). The wire messages carry their own copies.
    last_person_images: Vec<ImageAttachment>,
    /// Every image in the wire history in arrival order, ready for the bounded crop tool (J58):
    /// person attachments and tool pictures alike, rebuilt from `image_url` parts on restore.
    images: Vec<ChatImage>,
    /// Structured events captured for the local session sidecar (J47): drawn lines, streamed
    /// snapshots and tool calls/results, drained by the shell when it saves a turn.
    captured: Vec<Captured>,
    /// The reasoning text last captured for the sidecar, so unchanged carried-forward reasoning is
    /// not re-emitted as an alternating stream record on every content chunk (J54).
    captured_reasoning: String,
}

impl Conversation {
    /// An empty conversation.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one line, to the panel and to the history the model reads.
    pub fn push(&mut self, speaker: Speaker, text: impl Into<String>) {
        let text = text.into();
        self.messages.push(message_of(speaker, &text));
        let at = now_millis();
        self.captured.push(Captured::Line { speaker: stored_speaker(speaker), text: text.clone(), at });
        self.lines.push(Line { speaker, text });
        self.open = None;
        self.open_reasoning = None;
        if speaker == Speaker::Person {
            self.last_person_images.clear();
        }
    }

    /// Adds one person message with optional image attachments (J38).
    ///
    /// Text-only messages keep the string content of [`Self::push`]. A message with images becomes
    /// one multimodal user message: a text part when there is text, then one `image_url` part per
    /// attachment as a data URL, which is the OpenAI-compatible wire's own shape. The transcript
    /// line names the attachments so the person sees what was sent, and the bytes never enter a
    /// document, the history or a log.
    pub fn push_with_images(
        &mut self,
        speaker: Speaker,
        text: impl Into<String>,
        images: &[ImageAttachment],
    ) -> Result<(), AttachmentError> {
        let text = text.into();
        if images.is_empty() || speaker != Speaker::Person {
            self.push(speaker, text);
            return Ok(());
        }
        if images.len() > MAX_ATTACHMENTS {
            return Err(AttachmentError::TooMany);
        }
        let mut parts = Vec::with_capacity(images.len().saturating_add(1));
        if !text.trim().is_empty() {
            parts.push(json!({ "type": "text", "text": text }));
        }
        for image in images {
            parts.push(json!({
                "type": "image_url",
                "image_url": { "url": image.data_url() },
            }));
            self.images.push(ChatImage::ready(image.clone()));
        }
        self.messages.push(json!({ "role": "user", "content": parts }));
        let names: Vec<&str> = images.iter().map(|image| image.name.as_str()).collect();
        let line = if text.trim().is_empty() {
            format!("[images: {}]", names.join(", "))
        } else {
            format!("{text}\n[images: {}]", names.join(", "))
        };
        self.captured.push(Captured::Line { speaker: stored_speaker(speaker), text: line.clone(), at: now_millis() });
        self.lines.push(Line { speaker, text: line });
        self.open = None;
        self.last_person_images = images.to_vec();
        Ok(())
    }

    /// The images attached to the latest person message, empty for a text-only message.
    pub fn last_person_images(&self) -> &[ImageAttachment] {
        &self.last_person_images
    }

    /// Every image in the conversation's wire history, in arrival order, for the crop tool (J58).
    pub fn images(&self) -> &[ChatImage] {
        &self.images
    }

    /// Adds one line the panel draws and the history does not carry.
    ///
    /// It is how the program's own report of a batch travels: the model already holds the same
    /// sentence as the answer to its call, and a second copy as a `user` turn would be the program
    /// talking to itself. A tool call and its answer are the same case ([`Self::push_answer`],
    /// [`Self::push_tool_result`]).
    pub fn push_line(&mut self, speaker: Speaker, text: impl Into<String>) {
        if speaker != Speaker::Reasoning {
            self.open_reasoning = None;
        }
        let text = text.into();
        self.captured.push(Captured::Line { speaker: stored_speaker(speaker), text: text.clone(), at: now_millis() });
        self.lines.push(Line { speaker, text });
    }

    /// Adds lines the backend already wrote, in their own order.
    ///
    /// A backend that speaks a protocol of its own reports what it said and what it did as lines of
    /// this conversation, so the panel draws one transcript whichever backend is behind it. They are
    /// drawn only: that backend writes its own history.
    pub fn extend(&mut self, lines: Vec<Line>) {
        for line in lines {
            self.push_line(line.speaker, line.text);
        }
    }

    /// Every line, oldest first.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The conversation as the wire sends it back, oldest message first.
    pub fn messages(&self) -> &[Value] {
        &self.messages
    }

    /// Records the model's own answer: its words and the calls it made, as one message.
    ///
    /// An answer that names a tool is one assistant message carrying both, which is what the wire
    /// expects and what the model reads back: its own words and what it asked for.
    pub fn push_answer(&mut self, reply: &Reply) {
        // The model's reasoning is its own block above the answer, never part of the assistant
        // message the wire replays (J40).
        if !reply.reasoning.trim().is_empty() {
            self.draw_reasoning(&reply.reasoning);
        }
        // The words go into the line this answer is drawn in, whether it is still arriving or whole:
        // a piece carries what was said so far, so the line grows instead of a label appearing per
        // token, and the whole answer replaces it with the same text it ended on (J26).
        if !reply.text.trim().is_empty() {
            self.draw_so_far(&reply.text);
        }
        let at = now_millis();
        if !reply.reasoning.trim().is_empty() && reply.reasoning != self.captured_reasoning {
            self.captured_reasoning = reply.reasoning.clone();
            self.captured.push(Captured::Stream {
                speaker: StoredSpeaker::Reasoning,
                text: reply.reasoning.clone(),
                at,
            });
        }
        if !reply.text.trim().is_empty() {
            self.captured.push(Captured::Stream { speaker: StoredSpeaker::Agent, text: reply.text.clone(), at });
        }
        if !reply.more {
            self.captured_reasoning.clear();
        }
        if reply.more {
            // Nothing enters the history yet: the wire says one assistant message per answer, and
            // half a sentence is not one.
            return;
        }
        for call in &reply.tool_calls {
            self.captured.push(Captured::ToolCall {
                id: call.id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
                fault: call.fault.clone(),
                at,
            });
        }
        self.open = None;
        self.open_reasoning = None;
        if reply.tool_calls.is_empty() {
            if !reply.text.trim().is_empty() {
                self.messages.push(message_of(Speaker::Agent, &reply.text));
            }
            return;
        }
        let calls: Vec<Value> = reply.tool_calls.iter().map(tool_call_message).collect();
        let content = if reply.text.trim().is_empty() { Value::Null } else { Value::String(reply.text.clone()) };
        self.messages.push(json!({
            "role": "assistant",
            "content": content,
            "tool_calls": calls,
        }));
    }

    /// Draws the words of an answer still arriving, in the line that answer is growing in.
    ///
    /// The piece carries the whole of what was said so far rather than the delta, so this replaces
    /// the open line's text instead of appending: a backend that repeats itself, or a frame that
    /// takes two pieces at once, still leaves one answer on the screen.
    fn draw_so_far(&mut self, text: &str) {
        if let Some(line) = self.open.and_then(|open| self.lines.get_mut(open))
            && line.speaker == Speaker::Agent
        {
            line.text = text.to_owned();
            return;
        }
        self.lines.push(Line { speaker: Speaker::Agent, text: text.to_owned() });
        self.open = self.lines.len().checked_sub(1);
    }

    /// Draws or grows one assistant turn's reasoning block, separate from the spoken answer.
    fn draw_reasoning(&mut self, text: &str) {
        if let Some(line) = self.open_reasoning.and_then(|open| self.lines.get_mut(open))
            && line.speaker == Speaker::Reasoning
        {
            line.text = text.to_owned();
            return;
        }
        self.lines.push(Line { speaker: Speaker::Reasoning, text: text.to_owned() });
        self.open_reasoning = self.lines.len().checked_sub(1);
    }

    /// Records what one tool call answered, tied to it by the wire's id.
    pub fn push_tool_result(&mut self, call: &ToolCall, answer: &Value) {
        let answer = bound_result(answer.clone());
        self.captured.push(Captured::ToolResult {
            id: call.id.clone(),
            ok: answer.get("error").is_none(),
            result: answer.clone(),
            at: now_millis(),
        });
        self.messages.push(json!({
            "role": "tool",
            "tool_call_id": call.id,
            "content": answer.to_string(),
        }));
    }

    /// Records one tool answer including a picture block when the tool drew one (J54).
    pub fn push_tool_answer(&mut self, call: &ToolCall, answer: &Answer) {
        self.push_tool_result(call, answer.body());
        let Some(png) = answer.image() else { return };
        let name = format!("{}.png", call.name);
        let Ok(image) = ImageAttachment::from_bytes(name, png.to_vec()) else { return };
        let data_url = image.data_url();
        let text = format!(
            "The program reports the {} picture ({} x {}, {} bytes):",
            call.name,
            image.width,
            image.height,
            image.bytes().len()
        );
        self.messages.push(json!({
            "role": "user",
            "content": [
                { "type": "text", "text": text },
                { "type": "image_url", "image_url": { "url": data_url } },
            ],
        }));
        self.push_line(
            Speaker::Tool,
            format!(
                "{} returned an image ({} x {}, {} bytes)",
                call.name,
                image.width,
                image.height,
                image.bytes().len()
            ),
        );
        self.captured.push(Captured::Image {
            call_id: call.id.clone(),
            attachment: crate::sessions::AttachmentMeta::of(&image),
            at: now_millis(),
        });
        self.images.push(ChatImage::ready(image));
    }

    /// Forgets everything, which is what closing the tab does with it.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.messages.clear();
        self.brief.clear();
        self.open = None;
        self.open_reasoning = None;
        self.last_person_images.clear();
        self.images.clear();
        self.captured.clear();
        self.captured_reasoning.clear();
    }

    /// Drains the structured events captured since the last call for the session sidecar (J47).
    pub fn take_captured(&mut self) -> Vec<Captured> {
        std::mem::take(&mut self.captured)
    }

    /// Restores a saved conversation for viewing and continuation (J47): drawn lines and the
    /// rebuilt wire history, keeping the given session id when one is provided.
    pub fn restore(&mut self, lines: Vec<Line>, messages: Vec<Value>) {
        self.clear();
        self.lines = lines;
        self.messages = messages;
        let mut ordinal = 1usize;
        for message in &self.messages {
            let Some(parts) = message.get("content").and_then(Value::as_array) else {
                continue;
            };
            for part in parts {
                if part.get("type").and_then(Value::as_str) != Some("image_url") {
                    continue;
                }
                let image = match part.pointer("/image_url/url").and_then(Value::as_str) {
                    Some(url) => ChatImage::from_data_url(ordinal, url),
                    None => ChatImage::unreadable(ordinal, "the image part carries no data URL"),
                };
                self.images.push(image);
                ordinal = ordinal.saturating_add(1);
            }
        }
    }

    /// Whether the conversation holds nothing yet.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Names the live scene the backend should read before its next answer.
    pub fn set_brief(&mut self, brief: impl Into<String>) {
        self.brief = brief.into();
    }

    /// The live scene, or an empty string where the backend reads it through its own tools.
    pub fn brief(&self) -> &str {
        &self.brief
    }
}

/// A cost one backend reported alongside usage: an amount and the currency it is in (J46).
///
/// Both parts are optional by absence: a backend that reports no cost, or an amount without its
/// currency, leaves the whole cost absent so the panel never invents one.
#[derive(Clone, Debug, PartialEq)]
pub struct Cost {
    /// Amount in the backend's own currency; finite and non-negative.
    pub amount: f64,
    /// The currency label the backend reported with the amount.
    pub currency: String,
}

impl Cost {
    /// Whether the cost carries a finite non-negative amount and a non-empty currency.
    pub fn is_valid(&self) -> bool {
        self.amount.is_finite() && self.amount >= 0.0 && !self.currency.trim().is_empty()
    }
}

/// Token usage and optional cost one backend reported for one reply, or the running total of a turn (J39, J46).
///
/// Every field is optional because a backend may report only some of them: a missing number is
/// shown as missing and never invented as zero (the panel prints a dash). The wire's own names are
/// read when a response carries them; a backend that reports nothing leaves the whole value absent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// Input (prompt) tokens.
    pub prompt_tokens: Option<u64>,
    /// Output (completion) tokens.
    pub completion_tokens: Option<u64>,
    /// Total tokens when the backend reports one; otherwise derived from the two halves by [`Self::total`].
    pub total_tokens: Option<u64>,
    /// Cached input tokens when reported.
    pub cached_tokens: Option<u64>,
    /// Cost reported by the backend, with its currency; never estimated from tokens.
    pub cost: Option<Cost>,
}

/// Reads a finite non-negative cost amount from a JSON number or numeric string.
fn cost_amount(value: &Value) -> Option<f64> {
    let amount = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (amount.is_finite() && amount >= 0.0).then_some(amount)
}

/// Reads a non-empty currency label, bounded so a hostile backend cannot grow the panel.
fn cost_currency(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.chars().take(16).collect())
}

/// Reads an optional backend-reported cost from the usage object or its surrounding value.
fn cost_of(source: &Value) -> Option<Cost> {
    let raw = source.get("cost").or_else(|| source.get("total_cost"))?;
    let cost = match raw {
        Value::Object(object) => {
            let amount = object.get("amount").or_else(|| object.get("value")).and_then(cost_amount)?;
            let currency = object.get("currency").or_else(|| object.get("unit")).and_then(cost_currency)?;
            Cost { amount, currency }
        }
        _ => {
            let amount = cost_amount(raw)?;
            let currency = source.get("currency").or_else(|| source.get("cost_currency")).and_then(cost_currency)?;
            Cost { amount, currency }
        }
    };
    cost.is_valid().then_some(cost)
}

impl Usage {
    /// Reads a usage object from a response or update, accepting the OpenAI and ACP spellings.
    pub fn from_wire(value: &Value) -> Option<Self> {
        let source = value.get("usage").unwrap_or(value);
        let number = |keys: &[&str]| keys.iter().find_map(|key| source.get(*key).and_then(Value::as_u64));
        let nested = source.get("prompt_tokens_details").or_else(|| source.get("promptTokensDetails"));
        let cached_nested = nested.and_then(|details| {
            details.get("cached_tokens").or_else(|| details.get("cachedTokens")).and_then(Value::as_u64)
        });
        let usage = Self {
            prompt_tokens: number(&["prompt_tokens", "input_tokens", "inputTokens"]),
            completion_tokens: number(&["completion_tokens", "output_tokens", "outputTokens"]),
            total_tokens: number(&["total_tokens", "totalTokens"]),
            cached_tokens: number(&["cached_tokens", "cachedTokens", "cache_read_input_tokens"]).or(cached_nested),
            cost: cost_of(source),
        };
        (!usage.is_empty()).then_some(usage)
    }

    /// Adds `other`'s reported numbers to this total, field by field.
    pub fn accumulate(&mut self, other: Self) {
        fn add(total: &mut Option<u64>, value: Option<u64>) {
            if let Some(value) = value {
                *total = Some(total.unwrap_or(0).saturating_add(value));
            }
        }
        add(&mut self.prompt_tokens, other.prompt_tokens);
        add(&mut self.completion_tokens, other.completion_tokens);
        add(&mut self.total_tokens, other.total_tokens);
        add(&mut self.cached_tokens, other.cached_tokens);
        if let Some(cost) = other.cost {
            match &mut self.cost {
                Some(total) if total.currency.eq_ignore_ascii_case(&cost.currency) => {
                    let sum = total.amount + cost.amount;
                    if sum.is_finite() {
                        total.amount = sum;
                    }
                }
                Some(_) => {}
                None => self.cost = Some(cost),
            }
        }
    }

    /// Whether the backend reported no number at all.
    pub fn is_empty(&self) -> bool {
        self.prompt_tokens.is_none()
            && self.completion_tokens.is_none()
            && self.total_tokens.is_none()
            && self.cached_tokens.is_none()
            && self.cost.is_none()
    }

    /// The total, the reported one when it exists and the sum of the two halves otherwise.
    pub fn total(&self) -> Option<u64> {
        self.total_tokens.or_else(|| match (self.prompt_tokens, self.completion_tokens) {
            (Some(prompt), Some(completion)) => Some(prompt.saturating_add(completion)),
            (Some(one), None) | (None, Some(one)) => Some(one),
            (None, None) => None,
        })
    }
}

/// What the model answered: words for the person and, when it acts, one batch of commands.
///
/// The batch is the model's whole answer, not one command of it: a turn that needs twenty commands
/// sends them as one list, so the history stays one entry per message (ADR 0187). The checklist is
/// the turn's `todo_write` items — chat state that is never undoable and never serialised
/// (ADR 0190).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    /// What the model says. Empty when the answer is only a call.
    pub text: String,
    /// The model's reasoning/thinking for this reply, separate from [`Self::text`] (J40).
    pub reasoning: String,
    /// The commands the answer asks for, in order; empty when the answer only speaks.
    pub calls: Vec<BatchStep>,
    /// The steps the model says it is working through, shown beside the conversation.
    pub checklist: Vec<String>,
    /// Every tool call the answer made, in the order it made them.
    ///
    /// They are what the history is sent back with: the batch is one of them and a read is another,
    /// and a call whose arguments could not be read carries its sentence in
    /// [`ToolCall::fault`] so the turn answers it instead of ending.
    pub tool_calls: Vec<ToolCall>,
    /// Lines that are not the model speaking: a tool call it made and what came of it.
    ///
    /// A backend that owns the model loop reports its work through these instead of through
    /// [`Self::calls`], because the tools are the server's and the process calls them itself
    /// (ADR 0230). They are appended after [`Self::text`] and in the order the agent said them.
    pub lines: Vec<Line>,
    /// Whether this is part of an answer still being spoken rather than the answer.
    ///
    /// A streaming backend hands a chunk over as soon as it arrives, so the person watches the
    /// agent talk instead of a spinner. The request it answers stays in flight, which is what keeps
    /// [`Turn`] from asking again: only the last reply of an answer ends anything.
    ///
    /// The two halves of a piece mean different things and both are drawn at once:
    ///
    /// - [`Self::text`] is the answer **so far** and not the delta, so the panel replaces the line
    ///   it drew instead of adding one per token;
    /// - [`Self::lines`] are pieces drawn as they come and never replaced, which is how a backend
    ///   that owns the loop reports a tool it called between two sentences.
    ///
    /// Nothing enters the wire's history until the answer is whole: a model reads one assistant
    /// message per answer.
    pub more: bool,
    /// Token usage the backend reported for this reply, when it reported any (J39).
    pub usage: Option<Usage>,
    /// The wire's `finish_reason` for this reply (`stop`, `tool_calls`, `length`, …), when reported.
    pub finish_reason: Option<String>,
}

impl Reply {
    /// An answer in words alone.
    pub fn saying(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// An answer that asks for one batch, shaped as the wire would have carried it.
    pub fn calling(calls: Vec<BatchStep>) -> Self {
        let arguments = json!({ "steps": calls.iter().map(step_message).collect::<Vec<_>>() });
        let call = ToolCall::new("call-batch", BATCH_TOOL, arguments);
        Self { calls, tool_calls: vec![call], ..Self::default() }
    }

    /// An answer that asked to read one thing, shaped as the wire would have carried it.
    pub fn reading(name: impl Into<String>, arguments: Value) -> Self {
        let name = name.into();
        let call = ToolCall::new(format!("call-{name}"), name, arguments);
        Self { tool_calls: vec![call], ..Self::default() }
    }

    /// An answer carrying reasoning as well as (or instead of) words, for tests and scripted turns.
    pub fn with_reasoning(text: impl Into<String>, reasoning: impl Into<String>) -> Self {
        Self { text: text.into(), reasoning: reasoning.into(), ..Self::default() }
    }

    /// One more piece of an answer still arriving: the lines it said since the last piece.
    pub fn part(lines: Vec<Line>) -> Self {
        Self { lines, more: true, ..Self::default() }
    }

    /// The words of an answer still arriving, as much of them as has arrived.
    ///
    /// The text is the whole answer so far, never the delta, so the panel draws one growing
    /// sentence instead of a label per token (J26).
    pub fn saying_so_far(text: impl Into<String>) -> Self {
        Self { text: text.into(), more: true, ..Self::default() }
    }
}

/// Why a backend could not answer.
///
/// It is one sentence the panel draws, so it names what failed and never carries a key, a token or
/// a request body (ADR 0189).
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("{0}")]
pub struct BackendError(String);

impl BackendError {
    /// A failure with the sentence a person reads.
    pub fn new(sentence: impl Into<String>) -> Self {
        Self(sentence.into())
    }

    /// The sentence.
    pub fn sentence(&self) -> &str {
        &self.0
    }
}

/// The model behind the panel: one request at a time, answered out of band.
///
/// The two methods are a request and its answer rather than one blocking call, because a real
/// backend waits on a network and the window must not (ADR 0189): `ask` starts the work and returns,
/// and the frame asks `take` until the answer is there. A scripted backend answers immediately.
pub trait ChatBackend: fmt::Debug + Send {
    /// Starts one request against `transcript`, replacing any request still in flight.
    fn ask(&mut self, transcript: &Conversation);

    /// The answer to the request in flight, or `None` while it is still coming.
    fn take(&mut self) -> Option<Result<Reply, BackendError>>;

    /// Whether the backend has an answer to hand over, so a frame can tell "working" from "ready"
    /// without spending the answer.
    fn waiting(&self) -> bool {
        true
    }

    /// Tells the backend to abandon the request in flight, at its next safe point.
    ///
    /// A backend that owns the model loop runs work this side cannot interrupt, so the person's
    /// stop has to travel: the process is asked to cancel and answers with what it had already
    /// done. A backend that answers one request at a time needs nothing.
    fn cancel(&mut self) {}
}

/// What a turn may do besides ask the model: run one batch and answer one read call.
///
/// The turn never touches a session. The shell owns the document, so it answers both — a batch
/// through `Session::agent_batch_in` and a read through the same functions the tool server
/// publishes — which is what keeps one projection of the registry on every door (ADR 0185,
/// ADR 0191). A scripted door in a test answers the same two calls with values it chose.
pub trait Tools {
    /// Runs the steps of one `command_batch` answer and reports what it did.
    fn dispatch(&mut self, steps: &[BatchStep]) -> BatchReport;
    /// Answers one read call, as the tool server would.
    fn read(&mut self, call: &ToolCall) -> Answer;
}

/// A backend that answers from a fixed script, so a whole turn runs in a test without a network.
///
/// It is the first backend the tree has (ADR 0187: "a scripted model must run a whole task in
/// tests"): a test hands in the answers a model would have produced and the frame drives them
/// through the real turn, the real session and the real undo history. A script that answers in
/// pieces writes them in order after the piece that names the answer: everything between one
/// non-`more` reply and the next belongs to the same request, exactly as a stream does (J26).
#[derive(Clone, Debug, Default)]
pub struct Scripted {
    answers: VecDeque<Result<Reply, BackendError>>,
    pending: Option<Result<Reply, BackendError>>,
}

impl Scripted {
    /// A backend that answers with `answers`, in order.
    pub fn new(answers: Vec<Reply>) -> Self {
        Self { answers: answers.into_iter().map(Ok).collect(), pending: None }
    }

    /// The same, where one answer is a failure instead of a reply.
    pub fn with_failure(answers: Vec<Reply>, failure: BackendError) -> Self {
        let mut scripted = Self::new(answers);
        scripted.answers.push_back(Err(failure));
        scripted
    }

    /// How many answers are left, which a test reads instead of counting the frames.
    pub fn remaining(&self) -> usize {
        self.answers.len()
    }
}

impl ChatBackend for Scripted {
    fn ask(&mut self, _transcript: &Conversation) {
        // A script that ran out says so instead of leaving the turn waiting forever for an answer
        // no backend will ever send.
        self.pending = Some(self.next_answer());
    }

    fn take(&mut self) -> Option<Result<Reply, BackendError>> {
        let answer = self.pending.take()?;
        // A piece of an answer keeps the request in flight, so the next piece of the script is what
        // the backend hands over next: a scripted stream needs no second request (J26).
        if answer.as_ref().is_ok_and(|reply| reply.more) {
            self.pending = Some(self.next_answer());
        }
        Some(answer)
    }

    fn waiting(&self) -> bool {
        self.pending.is_none()
    }
}

impl Scripted {
    /// The answer the script holds next, or the sentence that says it has none.
    fn next_answer(&mut self) -> Result<Reply, BackendError> {
        self.answers.pop_front().unwrap_or_else(|| Err(BackendError::new("the scripted backend holds no more answers")))
    }
}

/// Why a turn paused instead of finishing: its own limit or repeated truncated replies (J59).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PauseReason {
    /// The configured reply allowance ran out (J46).
    ReplyLimit,
    /// The model kept hitting the output-token bound and hit the idle guard (J59).
    OutputTokens,
}

/// One turn of the conversation: the answers it has asked for, the batch each one named, and the
/// person's stop.
///
/// The shell drives it one step per frame ([`Turn::advance`]) and owns the backend, the conversation
/// and the session; the turn owns only its own progress, so a stopped turn drops with the panel and
/// leaves the document to the history that already holds it.
#[derive(Debug)]
pub struct Turn {
    calls: u32,
    /// Absolute reply count at which the current allowance pauses; `None` is unlimited until Stop.
    budget: Option<u32>,
    /// The configured allowance granted to this turn (copied into `budget` when it starts or resumes).
    limit: Option<u32>,
    asked: bool,
    stopped: bool,
    done: bool,
    /// Why the turn paused instead of finishing; `None` while running or done normally (J46, J59).
    pause: Option<PauseReason>,
    /// Whether any reply of this turn stopped at the output-token bound (J59).
    output_truncated: bool,
    /// The last reply is arriving in pieces, so the panel says thinking rather than waiting.
    streaming: bool,
    /// The backend failed; the turn ended with an error line.
    failed: bool,
    checklist: Vec<String>,
    /// The batch this turn has already dispatched, so an answer that repeats it verbatim does not
    /// build the same parts twice.
    ///
    /// Only a batch that ran is kept: a refused one may be corrected and asked again, which is what
    /// the refusal sentence is for.
    landed: Option<Vec<BatchStep>>,
    /// What the turn last did, named for the progress line the panel draws while it runs.
    ///
    /// It is the last step the agent dispatched or the tool it read with, in the agent's own words:
    /// a person waiting for an answer reads `panel.create` and knows what is happening, where a
    /// spinner tells them nothing (J26).
    current: Option<String>,
    /// Token usage accumulated from the replies of this turn (J39).
    usage: Usage,
    /// `command_batch` calls attempted in this turn (J54).
    batches: u32,
    /// Tool calls attempted in this turn (J54).
    tool_calls: u32,
    /// Read signatures already answered in this turn since the last dispatched batch (J54).
    reads_seen: Vec<String>,
    /// Consecutive rounds with no dispatched batch (J54).
    idle_rounds: u32,
    /// Whether a build batch changed the document in this turn (J57).
    build_changed: bool,
    /// Whether `blueprint_verify` passed after the last document change (J57).
    verified: bool,
}

impl Default for Turn {
    fn default() -> Self {
        Self::new()
    }
}

impl Turn {
    /// A turn that has not asked anything yet.
    pub fn new() -> Self {
        Self {
            calls: 0,
            budget: None,
            limit: None,
            asked: false,
            stopped: false,
            done: false,
            pause: None,
            output_truncated: false,
            streaming: false,
            failed: false,
            checklist: Vec::new(),
            landed: None,
            current: None,
            usage: Usage::default(),
            batches: 0,
            tool_calls: 0,
            reads_seen: Vec::new(),
            idle_rounds: 0,
            build_changed: false,
            verified: false,
        }
    }

    /// A turn with an optional reply limit; `None` or zero means unlimited until Stop (J46).
    pub fn with_limit(mut self, limit: Option<u32>) -> Self {
        self.limit = limit.filter(|calls| *calls > 0);
        self.budget = self.limit;
        self
    }

    /// The same turn with a budget of `calls` replies, which a test uses to reach the limit quickly.
    pub fn with_budget(self, calls: u32) -> Self {
        self.with_limit(Some(calls))
    }

    /// The configured reply allowance of this turn, or `None` when unlimited.
    pub fn limit(&self) -> Option<u32> {
        self.limit
    }

    /// Whether the turn paused at its configured reply limit or a repeated truncation (J46, J59).
    pub fn is_paused(&self) -> bool {
        self.pause.is_some()
    }

    /// Whether the turn paused because its configured reply allowance ran out (J46).
    pub fn is_paused_at_limit(&self) -> bool {
        matches!(self.pause, Some(PauseReason::ReplyLimit))
    }

    /// Whether the turn paused because truncated replies kept hitting the idle guard (J59).
    pub fn is_paused_at_output_limit(&self) -> bool {
        matches!(self.pause, Some(PauseReason::OutputTokens))
    }

    /// Whether the turn ended because the backend failed.
    pub fn is_failed(&self) -> bool {
        self.failed
    }

    /// Whether the latest reply is streaming in pieces (thinking) rather than only waiting.
    pub fn is_thinking(&self) -> bool {
        self.asked && self.streaming
    }

    /// Grants a fresh reply allowance to a turn paused at its limit or on repeated truncation,
    /// keeping its history and usage (J46, J59).
    pub fn resume_at_limit(&mut self) -> bool {
        let Some(pause) = self.pause.take() else {
            return false;
        };
        if self.limit.is_some() {
            let allowance = self.limit.unwrap_or(0);
            self.budget = Some(self.calls.saturating_add(allowance));
        } else if matches!(pause, PauseReason::ReplyLimit) {
            self.pause = Some(pause);
            return false;
        }
        self.idle_rounds = 0;
        self.output_truncated = false;
        self.done = false;
        self.stopped = false;
        true
    }

    /// The person's stop. It lands at the next call boundary, never inside a batch.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// Whether the person stopped it.
    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Whether the turn is over: the model spoke and asked for nothing, the backend failed, the
    /// budget ran out or the person stopped it.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Whether the turn is waiting for the backend's answer.
    pub fn is_asking(&self) -> bool {
        self.asked && !self.done
    }

    /// The checklist the model last sent, in its own order.
    pub fn checklist(&self) -> &[String] {
        &self.checklist
    }

    /// How many replies the turn has taken, which the panel prints as "3/12" if it ever needs to.
    pub fn calls(&self) -> u32 {
        self.calls
    }

    /// Token usage and cost accumulated from this turn's replies, empty when no backend reported any (J39, J46).
    pub fn usage(&self) -> Usage {
        self.usage.clone()
    }

    /// What the turn last did — the step it dispatched or the read it made — while it runs.
    ///
    /// `None` before the first answer names anything, which is the state a person sees while the
    /// model is still thinking.
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// One step of the turn, at a frame boundary.
    ///
    /// Exactly one of four things happens: the person's stop ends the turn without asking anything
    /// more, an answer that arrived is taken and its calls answered, a reply is asked for, or the
    /// budget ends the turn. `tools` runs one batch against the document the person is looking at
    /// and answers a read; the turn never touches a session itself.
    pub fn advance(
        &mut self,
        backend: &mut dyn ChatBackend,
        conversation: &mut Conversation,
        lang: Lang,
        tools: &mut dyn Tools,
    ) {
        if self.done {
            return;
        }
        if self.stopped {
            backend.cancel();
            conversation.push(Speaker::Note, Message::AssistantStoppedLine.text(lang));
            self.done = true;
            return;
        }
        if self.asked {
            let Some(answer) = backend.take() else {
                return;
            };
            self.asked = false;
            match answer {
                Err(error) => {
                    conversation.push(Speaker::Error, error.sentence().to_owned());
                    self.failed = true;
                    self.done = true;
                }
                Ok(reply) => {
                    self.receive(reply, conversation, lang, tools);
                }
            }
            return;
        }
        if let Some(budget) = self.budget
            && self.calls >= budget
        {
            conversation.push(Speaker::Note, Message::AssistantLimitNotice.with(lang, [budget.to_string()]));
            self.pause = Some(PauseReason::ReplyLimit);
            self.done = true;
            return;
        }
        backend.ask(conversation);
        self.asked = true;
        self.streaming = false;
        self.calls = self.calls.saturating_add(1);
    }

    /// Takes one answer: its words, its checklist, its reads and, when it names them, its batch.
    ///
    /// Every call is answered, in the order the model made it, and the answer goes into the history
    /// tied to the call by the wire's id: a read that came before the batch is a schema the build
    /// used, and a batch that came before a read is what a verification read sees (ADR 0185). A
    /// piece of an answer still arriving appends what it says and leaves the request in flight,
    /// which is how a process that streams its work is watched instead of waited for (ADR 0230).
    fn receive(&mut self, reply: Reply, conversation: &mut Conversation, lang: Lang, tools: &mut dyn Tools) {
        let truncated = reply.finish_reason.as_deref() == Some("length");
        if !reply.more
            && !truncated
            && reply.tool_calls.is_empty()
            && self.build_changed
            && !self.verified
            && claims_completion(&reply.text)
        {
            conversation.push(Speaker::Note, Message::AssistantVerifyRequiredLine.text(lang));
            self.idle_rounds = self.idle_rounds.saturating_add(1);
            if self.idle_rounds >= MAX_IDLE_ROUNDS {
                let sentence = Message::AssistantIdleLoopLine.with(lang, [MAX_IDLE_ROUNDS.to_string()]);
                conversation.push(Speaker::Note, sentence);
                self.done = true;
            }
            return;
        }
        conversation.push_answer(&reply);
        conversation.extend(reply.lines.clone());
        if let Some(usage) = reply.usage {
            self.usage.accumulate(usage);
        }
        if reply.more {
            if !reply.checklist.is_empty() {
                self.checklist = reply.checklist;
            }
            self.streaming = true;
            self.asked = true;
            return;
        }
        self.streaming = false;
        self.checklist = reply.checklist;
        if truncated {
            self.output_truncated = true;
            conversation.push(Speaker::Note, Message::AssistantReplyTruncatedLine.text(lang));
        }
        if reply.tool_calls.is_empty() {
            if truncated {
                // A cut-off reply is not an answer: ask again within the J54 caps and pause
                // readably when the repeated truncations reach the idle guard (J59).
                self.idle_rounds = self.idle_rounds.saturating_add(1);
                if self.idle_rounds >= MAX_IDLE_ROUNDS {
                    self.pause_for_output(lang, conversation);
                }
                return;
            }
            // The model spoke and asked for nothing: the answer is the answer.
            self.done = true;
            return;
        }
        let mut dispatched = false;
        for call in reply.tool_calls.iter() {
            self.tool_calls = self.tool_calls.saturating_add(1);
            if self.tool_calls > MAX_TOOL_CALLS_PER_TURN {
                let sentence = Message::AssistantToolLimitLine.with(lang, [MAX_TOOL_CALLS_PER_TURN.to_string()]);
                conversation.push_line(Speaker::Tool, tool_line(call));
                conversation.push_line(Speaker::Note, sentence.clone());
                conversation.push_tool_result(call, &json!({ "error": sentence }));
                self.done = true;
                break;
            }
            if let Some(fault) = &call.fault {
                conversation.push_line(Speaker::Tool, tool_line(call));
                conversation.push_tool_result(call, &json!({ "error": fault }));
                continue;
            }
            match call.name.as_str() {
                CHECKLIST_TOOL => {
                    conversation.push_tool_result(call, &json!({ "ok": true }));
                }
                crate::tools::TOOL_SCRATCHPAD => {
                    let result = match serde_json::from_value::<crate::tools::ScratchpadCall>(call.arguments.clone()) {
                        Ok(scratchpad) => json!({
                            "ok": true,
                            "state": scratchpad.state,
                            "next": scratchpad.next,
                        }),
                        Err(error) => json!({ "error": format!("`{}` cannot read its arguments: {error}", call.name) }),
                    };
                    self.current = Some(call.name.clone());
                    conversation.push_line(Speaker::Tool, tool_line(call));
                    conversation.push_tool_result(call, &result);
                }
                BATCH_TOOL => {
                    // One batch per answer: `Reply::calls` is every step the answer named, so a
                    // second batch call in one message would run them twice.
                    if dispatched || self.landed.as_deref() == Some(reply.calls.as_slice()) {
                        conversation.push_line(Speaker::Tool, tool_line(call));
                        conversation.push_line(Speaker::Note, Message::AssistantRepeatedLine.text(lang));
                        conversation.push_tool_result(call, &json!({ "note": REPEAT_SENTENCE }));
                        continue;
                    }
                    if self.batches >= MAX_BATCHES_PER_TURN {
                        let sentence = Message::AssistantBatchLimitLine.with(lang, [MAX_BATCHES_PER_TURN.to_string()]);
                        conversation.push_line(Speaker::Tool, tool_line(call));
                        conversation.push_line(Speaker::Note, sentence.clone());
                        conversation.push_tool_result(call, &json!({ "error": sentence }));
                        self.done = true;
                        break;
                    }
                    dispatched = true;
                    self.batches = self.batches.saturating_add(1);
                    self.idle_rounds = 0;
                    self.output_truncated = false;
                    self.reads_seen.clear();
                    if let Some(last) = reply.calls.last() {
                        self.current = Some(last.command().to_owned());
                    }
                    let report = tools.dispatch(&reply.calls);
                    let sentence = describe(&report, lang);
                    conversation.push_line(Speaker::Tool, tool_line(call));
                    conversation.push_line(Speaker::Note, sentence.clone());
                    conversation.push_tool_result(call, &json!({ "note": sentence }));
                    if report.landed() && report.content_changed() {
                        if is_build_batch(&reply.calls) {
                            self.build_changed = true;
                        }
                        if self.build_changed {
                            self.verified = false;
                        }
                    }
                    if !matches!(report.effect(), BatchEffect::RolledBack) {
                        self.landed = Some(reply.calls.clone());
                    }
                }
                _ => {
                    let signature = format!("{}:{}", call.name, call.arguments);
                    if self.reads_seen.contains(&signature) {
                        let sentence = Message::AssistantRepeatedReadLine.text(lang);
                        conversation.push_line(Speaker::Tool, tool_line(call));
                        conversation.push_line(Speaker::Note, sentence);
                        conversation.push_tool_result(call, &json!({ "error": sentence }));
                        self.done = true;
                        break;
                    }
                    self.reads_seen.push(signature);
                    let answer = tools.read(call);
                    if call.name == TOOL_BLUEPRINT_VERIFY {
                        self.verified = passing_verify(&answer);
                    }
                    self.current = Some(call.name.clone());
                    conversation.push_line(Speaker::Tool, tool_line(call));
                    conversation.push_tool_answer(call, &answer);
                }
            }
        }
        if !dispatched {
            self.idle_rounds = self.idle_rounds.saturating_add(1);
            if self.idle_rounds >= MAX_IDLE_ROUNDS {
                if self.output_truncated {
                    self.pause_for_output(lang, conversation);
                } else {
                    let sentence = Message::AssistantIdleLoopLine.with(lang, [MAX_IDLE_ROUNDS.to_string()]);
                    conversation.push(Speaker::Note, sentence);
                    self.done = true;
                }
            }
        }
    }

    /// Pauses on repeated truncated replies with a visible Continue, never as a completed answer.
    fn pause_for_output(&mut self, lang: Lang, conversation: &mut Conversation) {
        conversation.push(Speaker::Note, Message::AssistantOutputLimitNotice.text(lang));
        self.pause = Some(PauseReason::OutputTokens);
        self.done = true;
    }
}

/// Whether a batch contains a furniture build or geometry edit rather than a pure label change
/// (J57). A build batch arms the `blueprint_verify` completion gate.
fn is_build_batch(steps: &[BatchStep]) -> bool {
    steps.iter().any(|step| {
        let command = step.command();
        if command == "node.rename" {
            return false;
        }
        [
            "panel.",
            "product.",
            "object.",
            "profile.",
            "plinth.",
            "array.",
            "boolean.",
            "catalogue.insert",
            "node.delete",
            "node.duplicate",
            "node.reparent",
            "node.placement",
            "node.pivot",
            "node.group",
            "node.ungroup",
        ]
        .iter()
        .any(|prefix| command.starts_with(prefix))
    })
}

/// Whether a `blueprint_verify` answer passed on the scene it read (J57).
fn passing_verify(answer: &Answer) -> bool {
    !answer.failed()
        && answer.body().get("verdict").and_then(Value::as_str) == Some("PASS")
        && answer.body().get("ok").and_then(Value::as_bool) == Some(true)
        && answer.body().get("issues").and_then(Value::as_array).is_some_and(Vec::is_empty)
}

/// Whether the model's closing words claim the build is finished (J57).
fn claims_completion(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "ready",
        "done",
        "complete",
        "completed",
        "built",
        "finished",
        "success",
        "готов",
        "собрано",
        "построено",
        "завершен",
        "завершён",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// The stored spelling of a drawn speaker (J47).
pub(crate) const fn stored_speaker(speaker: Speaker) -> StoredSpeaker {
    match speaker {
        Speaker::Person => StoredSpeaker::Person,
        Speaker::Agent => StoredSpeaker::Agent,
        Speaker::Tool => StoredSpeaker::Tool,
        Speaker::Note => StoredSpeaker::Note,
        Speaker::Error => StoredSpeaker::Error,
        Speaker::Reasoning => StoredSpeaker::Reasoning,
    }
}

/// One line of the conversation as the wire's message with the same content.
///
/// The two speakers that are the program's own reports travel as `user` turns that say so, because
/// the wire has three roles and the reports are neither the person nor the model speaking.
fn message_of(speaker: Speaker, text: &str) -> Value {
    let role = match speaker {
        Speaker::Agent => "assistant",
        Speaker::Person | Speaker::Tool | Speaker::Note | Speaker::Error | Speaker::Reasoning => "user",
    };
    let content = match speaker {
        Speaker::Person | Speaker::Agent => text.to_owned(),
        Speaker::Tool => format!("The program reports a tool call: {text}"),
        Speaker::Note => format!("The program reports: {text}"),
        Speaker::Error => format!("The program reports a backend error: {text}"),
        Speaker::Reasoning => format!("The program reports reasoning: {text}"),
    };
    json!({ "role": role, "content": content })
}

/// One tool call as the wire carries it: the id, the kind and the name with its arguments as JSON.
fn tool_call_message(call: &ToolCall) -> Value {
    json!({
        "id": call.id,
        "type": "function",
        "function": { "name": call.name, "arguments": call.arguments.to_string() },
    })
}

/// One step of a batch as the wire's `command_batch` carries it.
fn step_message(step: &BatchStep) -> Value {
    match step.name() {
        Some(name) => json!({ "command": step.command(), "params": step.params(), "as": name }),
        None => json!({ "command": step.command(), "params": step.params() }),
    }
}

/// The line a read leaves in the panel: the tool it named and, shortened, what it asked for.
fn tool_line(call: &ToolCall) -> String {
    let arguments = call.arguments.to_string();
    if arguments.chars().count() <= TOOL_LINE_CHARS {
        return format!("{} {arguments}", call.name);
    }
    let short: String = arguments.chars().take(TOOL_LINE_CHARS).collect();
    format!("{} {short}…", call.name)
}

/// What a batch did, in one sentence the panel draws and a person reads.
///
/// A planned batch says so instead of claiming a change: the mode is the person's, and the sentence
/// is where they meet it (ADR 0190). A refusal is appended because the command's own words are what
/// the model — and the person — act on.
fn describe(report: &BatchReport, lang: Lang) -> String {
    let counts =
        [report.created().len().to_string(), report.changed().len().to_string(), report.removed().len().to_string()];
    let mut sentence = match report.effect() {
        BatchEffect::Planned => Message::AssistantPlanLine.with(lang, counts),
        BatchEffect::Landed | BatchEffect::PartlyLanded => Message::AssistantLandedLine.with(lang, counts),
        BatchEffect::RolledBack => Message::AssistantRolledBackLine.with(lang, counts),
    };
    if let Some((_, error)) = report.refusal() {
        sentence.push_str(" · ");
        sentence.push_str(&Message::AssistantRefusedPart.with(lang, [error.to_string()]));
    }
    if !report.warnings().is_empty() {
        sentence.push_str(&format!(" · {}", Message::StatusWarnings.with(lang, [report.warnings().len()])));
    }
    sentence
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use engine::{AgentMode, EditScope, Session};
    use model::{Id, Node};
    use serde_json::json;
    use testkit::{sample_catalog, sample_product_project};

    /// A session with one panel the tests can rename, shared with the wire's own tests.
    pub(crate) fn session() -> (Session, Id) {
        let (project, product) = sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(session.open_product(product), "the fixture product opens");
        let panel = session
            .dispatch(
                "panel.create",
                &json!({
                    "parent": product.get(),
                    "name": "Side",
                    "nominal_size": {"length": 700_000, "width": 500_000},
                    "material": "1-1",
                    "placement": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1]},
                }),
            )
            .expect("the sample session takes a panel")
            .created_id()
            .expect("the panel was created");
        (session, panel)
    }

    fn rename(panel: Id, name: &str) -> BatchStep {
        BatchStep::new("node.rename", json!({ "node": panel.get(), "name": name }))
    }

    /// Runs `frames` frame boundaries of one turn against `session`, in the turn's one scope.
    ///
    /// It is the shell's half of [`Turn::advance`]: mint one scope per message, dispatch every batch
    /// of the message inside it, and close it when the turn is over. The door is the window's own
    /// ([`crate::reads::MessageDoor`]), so a read is answered by the functions the tool server uses.
    fn drive(
        turn: &mut Turn,
        backend: &mut dyn ChatBackend,
        conversation: &mut Conversation,
        session: &mut Session,
        scope: EditScope,
        frames: usize,
    ) {
        let mut door = crate::reads::MessageDoor::new(session, scope);
        for _ in 0..frames {
            turn.advance(backend, conversation, Lang::En, &mut door);
            if turn.is_done() {
                break;
            }
        }
        if turn.is_done() {
            session.end_edit();
        }
    }

    fn name(session: &Session, panel: Id) -> Option<String> {
        session.project().node(panel).map(|node: &Node| node.name().to_owned())
    }

    #[test]
    fn a_read_is_answered_in_the_history_and_the_turn_goes_on() {
        // A model that cannot read the registry guesses a command's fields, and a history that drops
        // its own calls leaves it guessing again (X130). The read is answered by the door, the call
        // and its answer are in what the model reads back, and the turn asks again instead of
        // ending on the first read.
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::reading(crate::tools::TOOL_LIST, json!({ "command": "panel.create" })),
            Reply::calling(vec![rename(panel, "Left")]),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "rename the side");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 8);

        assert_eq!(name(&session, panel).as_deref(), Some("Left"), "the answer after the read landed");
        let messages = conversation.messages();
        let called = messages
            .iter()
            .find(|message| message["role"] == "assistant" && message["tool_calls"].is_array())
            .expect("the model's own call is in the history it reads back");
        assert_eq!(called["tool_calls"][0]["function"]["name"], crate::tools::TOOL_LIST);
        let answered =
            messages.iter().find(|message| message["role"] == "tool").expect("the read's answer is there too");
        assert_eq!(answered["tool_call_id"], called["tool_calls"][0]["id"], "the answer names its call");
        assert!(
            answered["content"].as_str().is_some_and(|text| text.contains("panel.create")),
            "and carries the schema of the command it asked for: {answered}"
        );
        assert!(
            conversation
                .lines()
                .iter()
                .any(|line| line.speaker == Speaker::Tool && line.text.contains(crate::tools::TOOL_LIST)),
            "the person sees the work without reading the transport"
        );
    }

    #[test]
    fn a_calculation_read_answers_in_the_turn_and_the_batch_lands_once() {
        // J48: the calculator is a read on the same door as every other tool, and a calculation in
        // the same turn as a batch leaves the history readable and the document with one entry.
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::reading(
                crate::tools::TOOL_CALCULATE,
                json!({ "expressions": ["width / 2", "width * depth"], "variables": { "width": "1200 mm", "depth": "600 mm" } }),
            ),
            Reply::calling(vec![rename(panel, "Left")]),
            Reply::saying("calculated and renamed"),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "calculate and rename");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 8);

        assert!(turn.is_done());
        assert_eq!(name(&session, panel).as_deref(), Some("Left"));
        let messages = conversation.messages();
        let answered =
            messages.iter().find(|message| message["role"] == "tool").expect("the calculation answer is in history");
        let content = answered["content"].as_str().unwrap_or_default();
        assert!(content.contains("600 mm"), "the first result is in the answer: {content}");
        assert!(content.contains("720000 mm²"), "the area with units is in the answer: {content}");
        assert!(content.contains("steps"), "the intermediate steps are in the answer: {content}");
        session.undo().expect("the batch is one entry");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"));
    }

    #[test]
    fn the_same_batch_twice_in_one_turn_builds_once() {
        // A model that repeats itself is one answer, not two parts: the second copy is answered with
        // the sentence that says so, and the document keeps one part and one undo entry.
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let step = rename(panel, "Left");
        let mut backend = Scripted::new(vec![
            Reply::calling(vec![step.clone()]),
            Reply::calling(vec![step]),
            Reply::saying("renamed"),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "rename the side");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 8);

        assert!(turn.is_done(), "the spoken answer ends the turn");
        assert_eq!(name(&session, panel).as_deref(), Some("Left"));
        session.undo().expect("the turn is one entry");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"), "the repeated batch left no second entry");
        assert!(
            conversation.lines().iter().any(|line| line.text == Message::AssistantRepeatedLine.text(Lang::En)),
            "the person reads why nothing happened the second time: {:?}",
            conversation.lines()
        );
    }

    #[test]
    fn four_batches_land_and_the_fifth_refuses_without_a_document_change() {
        // J54: a turn may dispatch at most four command_batch calls; the fifth is refused readably
        // before anything runs, so the document, revision and undo history keep the four.
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let before = session.project().revision();
        let mut backend = Scripted::new(
            ["One", "Two", "Three", "Four", "Five"]
                .into_iter()
                .map(|name| Reply::calling(vec![rename(panel, name)]))
                .collect(),
        );
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "rename five times");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 16);

        assert!(turn.is_done(), "the fifth batch ended the turn at the cap");
        assert_eq!(name(&session, panel).as_deref(), Some("Four"), "the first four batches landed, the fifth did not");
        assert_eq!(
            session.project().revision().get(),
            before.get() + 4,
            "four batches moved the revision exactly four times"
        );
        assert!(
            conversation
                .lines()
                .iter()
                .any(|line| line.text == Message::AssistantBatchLimitLine.with(Lang::En, ["4".to_owned()])),
            "the refusal names the 4-batch limit: {:?}",
            conversation.lines()
        );
        let refused = conversation
            .messages()
            .iter()
            .rev()
            .find(|message| message["role"] == "tool")
            .expect("the fifth call has a tool result");
        assert!(
            refused["content"].as_str().is_some_and(|text| text.contains("batch limit")),
            "the model reads the refusal: {refused}"
        );
        session.undo().expect("the four batches share the message's one undo entry");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"), "one undo returns the whole message");
    }

    #[test]
    fn a_repeated_identical_read_hits_the_guard_and_stops_without_a_write() {
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let before = session.project().revision();
        let call = Reply::reading(crate::tools::TOOL_QUERY, json!({ "kind": "tree" }));
        let mut backend = Scripted::new(vec![call.clone(), call]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "read the tree twice");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 12);

        assert!(turn.is_done(), "the duplicate read stopped the turn");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"), "nothing in the document changed");
        assert_eq!(session.project().revision(), before, "and the revision stayed");
        assert!(
            conversation.lines().iter().any(|line| line.text == Message::AssistantRepeatedReadLine.text(Lang::En)),
            "the guard names the repeated read: {:?}",
            conversation.lines()
        );
    }

    #[test]
    fn twenty_rounds_of_no_change_reads_stop_at_the_turn_cap_without_writing() {
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let before = session.project().revision();
        let answers: Vec<Reply> = (0..20)
            .map(|index| Reply::reading(crate::tools::TOOL_SCRATCHPAD, json!({ "state": format!("round {index}") })))
            .collect();
        let mut backend = Scripted::new(answers);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "keep thinking");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 200);

        assert!(turn.is_done(), "the turn stopped at the cap");
        assert!(turn.calls() <= u32::from(u8::MAX) && turn.calls() <= MAX_IDLE_ROUNDS + 2);
        assert_eq!(name(&session, panel).as_deref(), Some("Side"), "no document write happened");
        assert_eq!(session.project().revision(), before);
        assert!(
            conversation
                .lines()
                .iter()
                .any(|line| line.text == Message::AssistantIdleLoopLine.with(Lang::En, [MAX_IDLE_ROUNDS.to_string()])),
            "the stop names the no-change loop: {:?}",
            conversation.lines()
        );
    }

    #[test]
    fn one_reply_with_more_than_thirty_two_tool_calls_stops_at_the_tool_cap() {
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let calls: Vec<ToolCall> = (0..33)
            .map(|index| {
                ToolCall::new(
                    format!("c{index}"),
                    crate::tools::TOOL_SCRATCHPAD,
                    json!({ "state": format!("state {index}") }),
                )
            })
            .collect();
        let mut backend = Scripted::new(vec![Reply { tool_calls: calls, ..Reply::default() }]);
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 16);

        assert!(turn.is_done());
        assert!(
            conversation
                .lines()
                .iter()
                .any(|line| line.text == Message::AssistantToolLimitLine.with(Lang::En, ["32".to_owned()])),
            "the refusal names the 32 tool calls: {:?}",
            conversation.lines()
        );
    }

    #[test]
    fn a_scratchpad_state_survives_into_later_wire_messages() {
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::reading(crate::tools::TOOL_SCRATCHPAD, json!({ "state": "width 800 confirmed; next create sides" })),
            Reply::calling(vec![rename(panel, "Left")]),
            Reply::saying("renamed"),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "build the side");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 12);

        let messages = conversation.messages();
        assert!(
            messages.iter().any(|message| {
                message["role"] == "assistant"
                    && message["tool_calls"].as_array().is_some_and(|calls| {
                        calls.iter().any(|call| {
                            call["function"]["name"] == crate::tools::TOOL_SCRATCHPAD
                                && call["function"]["arguments"]
                                    .as_str()
                                    .is_some_and(|arguments| arguments.contains("width 800 confirmed"))
                        })
                    })
            }),
            "the scratchpad call is replayed in the wire history: {messages:?}"
        );
        assert!(
            messages.iter().any(|message| {
                message["role"] == "tool"
                    && message["content"].as_str().is_some_and(|content| content.contains("width 800 confirmed"))
            }),
            "and its recorded state is in the tool answer: {messages:?}"
        );
    }

    #[test]
    fn streamed_reasoning_is_captured_once_even_when_every_content_piece_carries_it() {
        let mut conversation = Conversation::new();
        conversation.push_answer(&Reply {
            reasoning: "checked the opening".to_owned(),
            more: true,
            ..Reply::default()
        });
        for index in 0..50 {
            conversation.push_answer(&Reply {
                text: format!("word {index} "),
                reasoning: "checked the opening".to_owned(),
                more: true,
                ..Reply::default()
            });
        }
        conversation.push_answer(&Reply {
            text: "done".to_owned(),
            reasoning: "checked the opening".to_owned(),
            ..Reply::default()
        });
        let reasoning = conversation
            .take_captured()
            .into_iter()
            .filter(|event| matches!(event, Captured::Stream { speaker: StoredSpeaker::Reasoning, .. }))
            .count();
        assert_eq!(reasoning, 1, "reasoning is one stream record, not one per answer piece");
    }

    #[test]
    fn finish_reason_length_is_drawn_and_continues_to_the_next_reply() {
        // J59: a reply cut at the output-token bound is not an answer: the turn says so visibly
        // and asks again within its caps until the model finishes.
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply {
                text: "partial answer".to_owned(),
                reasoning: "Maybe choose ".to_owned(),
                finish_reason: Some("length".to_owned()),
                ..Reply::default()
            },
            Reply::saying("continued answer"),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "write a lot");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 12);

        assert!(turn.is_done(), "the continuation ended the turn normally");
        assert!(!turn.is_failed(), "the truncated reply was not an error");
        assert_eq!(turn.calls(), 2, "the cut reply was followed by one continuation");
        assert!(
            conversation
                .lines()
                .iter()
                .any(|line| { line.speaker == Speaker::Note && line.text.contains("finish_reason=length") }),
            "the truncation is visible, never silent: {:?}",
            conversation.lines()
        );
        assert_eq!(
            conversation.lines().last().map(|line| (line.speaker, line.text.as_str())),
            Some((Speaker::Agent, "continued answer")),
            "the continuation is the answer the person gets"
        );
        for lang in [Lang::En, Lang::Ru] {
            let note = Message::AssistantReplyTruncatedLine.text(lang);
            assert!(note.contains("finish_reason=length"), "the note names the wire bound in {lang:?}: {note}");
            assert!(!note.trim().is_empty());
        }
    }

    #[test]
    fn repeated_truncated_replies_pause_readably_and_continue_resumes() {
        // J59: if every reply hits the bound, the turn pauses at the idle guard with a visible
        // notice and Continue instead of pretending the cut answer was complete.
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut answers: Vec<Reply> = (0..MAX_IDLE_ROUNDS)
            .map(|_| Reply {
                reasoning: "Maybe choose ".to_owned(),
                finish_reason: Some("length".to_owned()),
                ..Reply::default()
            })
            .collect();
        answers.push(Reply::saying("continued and done"));
        let mut backend = Scripted::new(answers);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "write a lot");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, (MAX_IDLE_ROUNDS * 2 + 8) as usize);

        assert!(turn.is_done(), "the repeated truncations paused the turn");
        assert!(turn.is_paused_at_output_limit(), "the pause names the output-token reason");
        assert!(!turn.is_paused_at_limit(), "it is not disguised as a configured reply-limit pause");
        assert!(!turn.is_failed(), "it is not a backend error");
        assert!(
            conversation.lines().iter().any(|line| line.text == Message::AssistantOutputLimitNotice.text(Lang::En)),
            "the transcript says why the turn paused: {:?}",
            conversation.lines()
        );
        for lang in [Lang::En, Lang::Ru] {
            assert!(!Message::AssistantOutputLimitNotice.text(lang).trim().is_empty());
            assert!(!Message::AssistantStatusOutputLimit.text(lang).trim().is_empty());
        }
        assert!(turn.resume_at_limit(), "Continue resumes the same turn");
        assert!(!turn.is_done() && !turn.is_paused(), "the resumed turn runs again");
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 12);
        assert!(turn.is_done() && !turn.is_paused(), "the continued reply finishes the turn");
        assert_eq!(
            conversation.lines().last().map(|line| (line.speaker, line.text.as_str())),
            Some((Speaker::Agent, "continued and done"))
        );
    }

    #[test]
    fn an_oversized_tool_result_is_bounded_before_it_enters_the_wire() {
        let huge = json!({
            "materials": (0..2000).map(|index| json!({
                "id": format!("1-{index}"),
                "name": "PDF oak board with a very long workshop name ".repeat(2),
            })).collect::<Vec<_>>()
        });
        let bounded = bound_result(huge.clone());
        assert_eq!(bounded["truncated"], json!(true));
        assert_eq!(bounded["limit"], json!(CHAT_RESULT_BUDGET_BYTES));
        assert!(bounded["error"].as_str().is_some_and(|text| text.contains("budget")));
        assert!(bounded.to_string().len() < CHAT_RESULT_BUDGET_BYTES);

        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "list everything");
        let call = ToolCall::new("c1", crate::tools::TOOL_QUERY, json!({ "kind": "materials" }));
        conversation.push_tool_result(&call, &huge);
        let message = conversation
            .messages()
            .iter()
            .find(|message| message["role"] == "tool")
            .expect("the tool result entered history");
        let content = message["content"].as_str().expect("wire content is text");
        assert!(content.len() < CHAT_RESULT_BUDGET_BYTES, "the wire message is bounded: {} bytes", content.len());
        assert!(content.contains("truncated") && content.contains("narrow the query"), "{content}");
    }

    #[test]
    fn one_answer_runs_as_one_undo_entry_and_a_stopped_turn_writes_nothing_more() {
        // The whole turn at a frame boundary: ask, take, dispatch. The scope is the shell's, so the
        // second answer must never run once the person has stopped the turn.
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::calling(vec![rename(panel, "Left")]),
            Reply::calling(vec![rename(panel, "Right")]),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "rename the side");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert!(turn.is_asking(), "the first frame only asks");
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert_eq!(name(&session, panel).as_deref(), Some("Left"), "the answer landed");

        // The person stops the turn between two calls: the document keeps the first answer alone.
        turn.stop();
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert!(turn.is_done());
        assert_eq!(name(&session, panel).as_deref(), Some("Left"), "the stopped answer never ran");
        session.undo().expect("the whole turn is one entry");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"));
        session.undo().expect("the fixture's own creation is the entry under it");
        assert!(name(&session, panel).is_none(), "the turn left exactly one entry");
        assert!(conversation.lines().iter().any(|line| line.text == Message::AssistantStoppedLine.text(Lang::En)));
    }

    #[test]
    fn two_batches_of_one_turn_land_as_one_entry() {
        // ADR 0187: a model that needs twenty commands pays in calls, not in undo entries.
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::calling(vec![rename(panel, "Left")]),
            Reply::calling(vec![rename(panel, "Right")]),
            Reply::saying("both sides renamed"),
        ]);
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 16);

        assert!(turn.is_done(), "the model's last answer asked for nothing");
        assert_eq!(name(&session, panel).as_deref(), Some("Right"));
        session.undo().expect("one entry holds both calls");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"));
        session.undo().expect("the fixture's own creation is the entry under it");
        assert!(name(&session, panel).is_none(), "the two calls were one entry");
        assert_eq!(conversation.lines().last().map(|line| line.speaker), Some(Speaker::Agent));
    }

    #[test]
    fn a_plan_lands_nothing_and_says_what_it_would_do() {
        let (mut session, panel) = session();
        session.set_agent_mode(AgentMode::Plan);
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![Reply::calling(vec![rename(panel, "Left")])]);
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 4);

        assert_eq!(name(&session, panel).as_deref(), Some("Side"), "nothing was written");
        session.undo().expect("the fixture's creation is the only entry in the history");
        assert!(name(&session, panel).is_none(), "a plan added no entry of its own");
        let note = conversation
            .lines()
            .iter()
            .find(|line| line.text.contains("Plan:"))
            .expect("the plan is reported in the conversation");
        assert_eq!(note.speaker, Speaker::Note);
        assert!(note.text.contains("Nothing is written"), "the note says nothing was written: {}", note.text);
    }

    #[test]
    fn a_backend_that_fails_ends_the_turn_with_its_own_sentence() {
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::with_failure(vec![], BackendError::new("the endpoint did not answer"));
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 4);

        assert!(turn.is_done());
        let last = conversation.lines().last().expect("the failure is drawn");
        assert_eq!(last.speaker, Speaker::Error, "a backend failure is an error line, not a work note");
        assert_eq!(last.text, "the endpoint did not answer");
        session.undo().expect("the fixture's creation is the only entry in the history");
        assert!(!session.can_undo(), "a turn that could not answer wrote nothing");
    }

    #[test]
    fn the_budget_ends_a_turn_that_keeps_asking() {
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![Reply::calling(vec![rename(panel, "Left")]); 6]);
        let mut conversation = Conversation::new();
        let mut turn = Turn::new().with_budget(2);

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 16);

        assert!(turn.is_done(), "the budget ends it");
        assert!(turn.is_paused_at_limit(), "the turn paused at its configured reply limit");
        assert!(turn.calls() <= 2, "the turn asked for no more than its budget: {}", turn.calls());
        assert_eq!(
            conversation.lines().last().map(|line| line.text.as_str()),
            Some(Message::AssistantLimitNotice.with(Lang::En, ["2".to_owned()]).as_str())
        );
        assert!(backend.remaining() > 0, "the script still had answers the budget refused");
        session.undo().expect("what the turn did land is one entry");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"), "the budget stopped the second answer");
        session.undo().expect("the fixture's own creation is the entry under it");
        assert!(name(&session, panel).is_none());
    }

    /// A backend that answers one request in pieces, like a process that streams its work.
    ///
    /// It records the cancellation, because the person's stop has to reach a loop this side does
    /// not run (ADR 0230).
    #[derive(Debug, Default)]
    struct Streaming {
        pieces: std::collections::VecDeque<Reply>,
        cancelled: bool,
    }

    impl ChatBackend for Streaming {
        fn ask(&mut self, _transcript: &Conversation) {}

        fn take(&mut self) -> Option<Result<Reply, BackendError>> {
            self.pieces.pop_front().map(Ok)
        }

        fn waiting(&self) -> bool {
            self.pieces.is_empty()
        }

        fn cancel(&mut self) {
            self.cancelled = true;
        }
    }

    fn line(speaker: Speaker, text: &str) -> Line {
        Line { speaker, text: text.to_owned() }
    }

    #[test]
    fn a_piece_of_an_answer_is_drawn_and_the_request_stays_in_flight() {
        // A process that owns the model loop reports work as it happens: the words, the tool it
        // called and what came back are lines the panel draws between one frame and the next, and
        // the turn neither asks again nor ends until the last piece arrives (ADR 0230).
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut backend = Streaming {
            pieces: std::collections::VecDeque::from(vec![
                Reply::part(vec![line(Speaker::Tool, "command_batch · node.rename")]),
                Reply::part(vec![line(Speaker::Note, "refused: the document is in plan")]),
                Reply::default(),
            ]),
            cancelled: false,
        };
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 2);
        assert!(turn.is_asking(), "the first piece leaves the request in flight");
        assert_eq!(turn.calls(), 1, "a piece is not a second request");
        assert_eq!(conversation.lines().len(), 1, "the tool call is drawn at once");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert!(turn.is_asking(), "the refusal is another piece of the same answer");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert!(turn.is_done(), "the last piece ends the turn");
        assert_eq!(turn.calls(), 1, "one message, one request");
        let drawn: Vec<(Speaker, &str)> =
            conversation.lines().iter().map(|line| (line.speaker, line.text.as_str())).collect();
        assert_eq!(
            drawn,
            vec![(Speaker::Tool, "command_batch · node.rename"), (Speaker::Note, "refused: the document is in plan")]
        );
        assert!(!backend.cancelled, "a turn that finished was never cancelled");
    }

    #[test]
    fn a_streamed_answer_grows_in_one_line_and_lands_one_history_entry() {
        // J26: a model that answers as it thinks is watched instead of waited for. The piece carries
        // the answer so far, so the panel draws one growing sentence and the wire's history takes the
        // whole answer once.
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut backend = Streaming {
            pieces: std::collections::VecDeque::from(vec![
                Reply::saying_so_far("Renaming"),
                Reply::saying_so_far("Renaming the side"),
                Reply::saying("Renaming the side now."),
            ]),
            cancelled: false,
        };
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "rename the side");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert!(turn.is_asking(), "the first frame only asks");
        let drawn = |conversation: &Conversation| -> Vec<String> {
            conversation
                .lines()
                .iter()
                .filter(|line| line.speaker == Speaker::Agent)
                .map(|line| line.text.clone())
                .collect()
        };
        assert!(drawn(&conversation).is_empty(), "nothing is drawn before the model speaks");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert!(turn.is_asking(), "a piece leaves the request in flight");
        assert_eq!(drawn(&conversation), vec!["Renaming"], "the words so far are drawn at once");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert_eq!(drawn(&conversation), vec!["Renaming the side"], "the same line grew instead of a second one");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert!(turn.is_done(), "the whole answer ends the turn");
        assert_eq!(drawn(&conversation), vec!["Renaming the side now."], "no line was drawn twice");
        let spoken: Vec<&Value> =
            conversation.messages().iter().filter(|message| message["role"] == "assistant").collect();
        assert_eq!(spoken.len(), 1, "the history carries the answer once, whole: {spoken:?}");
        assert_eq!(spoken[0]["content"], "Renaming the side now.");
    }

    #[test]
    fn a_stop_in_the_middle_of_a_stream_keeps_what_was_already_said() {
        // J26: a streamed answer is read as it arrives, so the person's stop lands between two pieces
        // and not inside one: the words already drawn stay, the request is cancelled, and the turn
        // says it was stopped instead of pretending the answer finished.
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut backend = Streaming {
            pieces: std::collections::VecDeque::from(vec![
                Reply::saying_so_far("Renaming"),
                Reply::saying_so_far("Renaming the side"),
                Reply::saying("Renaming the side now."),
            ]),
            cancelled: false,
        };
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "rename the side");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 2);
        assert!(turn.is_asking(), "a piece left the request in flight");
        turn.stop();
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);

        assert!(turn.is_done(), "the stop ends the turn at the next piece boundary");
        assert!(backend.cancelled, "and reaches the backend that is writing the answer");
        let drawn: Vec<&str> = conversation
            .lines()
            .iter()
            .filter(|line| line.speaker == Speaker::Agent)
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(drawn, vec!["Renaming"], "what was said before the stop stays, and nothing more");
        assert_eq!(
            conversation.lines().last().map(|line| line.text.as_str()),
            Some(Message::AssistantStoppedLine.text(Lang::En))
        );
    }

    fn sample_image() -> ImageAttachment {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&320u32.to_be_bytes());
        bytes.extend_from_slice(&240u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        ImageAttachment::from_bytes("shot.png", bytes).expect("a PNG")
    }

    fn croppable_png() -> Vec<u8> {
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

    #[test]
    fn an_image_restored_from_a_saved_session_still_crops() {
        // J58: the wire history restores image_url parts, and an attachment is found by its 1-based
        // order there, so a restored session can still inspect a sketch crop.
        let dir = testkit::scratch_dir("chat-crop-restore").join("sessions");
        let _ = std::fs::remove_dir_all(&dir);
        let store = crate::SessionStore::at(dir);
        let now = crate::now_millis();
        let image = ImageAttachment::from_bytes("plan.png", croppable_png()).expect("a PNG");
        let meta = crate::SessionMeta::new(
            "chat-crop-restore",
            "look",
            crate::ProjectBinding::default(),
            crate::BackendInfo::none(),
            now,
        );
        let mut writer = store.create(meta, Vec::new()).expect("the session creates");
        writer
            .turn_start(
                1,
                now,
                crate::TurnStart {
                    text: "look at this".into(),
                    attachments: vec![crate::AttachmentMeta::of(&image)],
                    backend: crate::BackendInfo::none(),
                    project: crate::ProjectBinding::default(),
                    revision: None,
                },
            )
            .expect("the turn starts");
        writer.turn_end(1, now + 1, "done", 1, 1, crate::StoredUsage::default()).expect("the turn ends");
        let id = writer.id().to_owned();
        drop(writer);
        let loaded = store.load(&id).expect("the session loads");
        let mut conversation = Conversation::new();
        conversation.restore(Vec::new(), crate::wire_messages(&loaded.records));
        assert_eq!(conversation.images().len(), 1, "the restored attachment is in the image history");

        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let images = conversation.images().to_vec();
        let mut door = crate::reads::MessageDoor::new(&mut session, scope).with_images(&images);
        let answer = door.read(&ToolCall::new(
            "c1",
            crate::tools::TOOL_CROP,
            json!({"attachment": 1, "rect": [2, 1, 6, 5], "zoom": 2}),
        ));
        assert!(!answer.failed(), "a restored image crops: {:?}", answer.body());
        assert_eq!(answer.body()["source_width"], json!(8));
        assert_eq!(answer.body()["source_height"], json!(8));
        assert_eq!(answer.body()["rect"], json!([2, 1, 6, 5]));
        let png = answer.image().expect("the crop carries an image");
        let decoded = image::load_from_memory(png).expect("a PNG").to_rgba8();
        assert_eq!(decoded.dimensions(), (8, 8));
        assert_eq!(decoded.get_pixel(0, 0).0, [40, 30, 7, 255]);
        session.end_edit();
    }

    /// A scripted backend that keeps what it was asked, so a test sees the transcript the wire sees.
    #[derive(Debug)]
    struct Capturing {
        seen: std::sync::Arc<std::sync::Mutex<Vec<Conversation>>>,
    }

    impl ChatBackend for Capturing {
        fn ask(&mut self, transcript: &Conversation) {
            if let Ok(mut seen) = self.seen.lock() {
                seen.push(transcript.clone());
            }
        }

        fn take(&mut self) -> Option<Result<Reply, BackendError>> {
            Some(Ok(Reply::saying("I see it")))
        }
    }

    #[test]
    fn a_person_message_with_an_image_is_multimodal_and_keeps_its_transcript_chip() {
        let mut conversation = Conversation::new();
        conversation.push_with_images(Speaker::Person, "look", &[sample_image()]).expect("one image attaches");
        let message = conversation.messages().first().expect("the user message");
        assert_eq!(message["role"], "user");
        let parts = message["content"].as_array().expect("content parts");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0]["text"], "look");
        assert_eq!(parts[1]["type"], "image_url");
        assert!(
            parts[1]["image_url"]["url"].as_str().is_some_and(|url| url.starts_with("data:image/png;base64,")),
            "the wire carries a data URL"
        );
        assert!(conversation.lines()[0].text.contains("[images: shot.png]"), "{:?}", conversation.lines());
        assert_eq!(conversation.last_person_images().len(), 1);

        conversation.push(Speaker::Person, "plain text");
        assert!(conversation.last_person_images().is_empty(), "a text-only message clears the last images");
        assert!(conversation.messages().last().is_some_and(|m| m["content"].is_string()));
    }

    #[test]
    fn a_scripted_backend_receives_the_attached_image_when_asked() {
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut backend = Capturing { seen: std::sync::Arc::clone(&seen) };
        let mut conversation = Conversation::new();
        conversation.push_with_images(Speaker::Person, "what is this?", &[sample_image()]).expect("one image attaches");
        let mut turn = Turn::new();
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 3);
        assert!(turn.is_done());
        let captured = seen.lock().expect("the backend saw the transcript").clone();
        assert!(!captured.is_empty(), "the backend was asked");
        let message = captured[0].messages().first().expect("the user message");
        let parts = message["content"].as_array().expect("multimodal parts");
        assert_eq!(parts[1]["type"], "image_url");
        assert!(
            parts[1]["image_url"]["url"].as_str().is_some_and(|url| url.contains("data:image/png;base64,")),
            "the backend received the encoded image"
        );
        assert_eq!(conversation.lines().last().map(|line| line.text.as_str()), Some("I see it"));
    }

    #[test]
    fn too_many_images_are_refused_with_a_readable_sentence() {
        let images: Vec<ImageAttachment> = (0..=MAX_ATTACHMENTS).map(|_| sample_image()).collect();
        let mut conversation = Conversation::new();
        let error = conversation.push_with_images(Speaker::Person, "too many", &images).expect_err("refused");
        assert_eq!(error, AttachmentError::TooMany);
        assert!(error.to_string().contains("at most"), "{error}");
        assert!(conversation.messages().is_empty(), "nothing reached the wire");
    }

    #[test]
    fn reasoning_is_drawn_in_its_own_block_and_never_enters_the_assistant_history() {
        let mut conversation = Conversation::new();
        conversation.push_answer(&Reply { reasoning: "Let me check".to_owned(), more: true, ..Reply::default() });
        conversation.push_answer(&Reply {
            reasoning: "Let me check the shelf".to_owned(),
            text: "Done".to_owned(),
            ..Reply::default()
        });
        let lines: Vec<(Speaker, &str)> =
            conversation.lines().iter().map(|line| (line.speaker, line.text.as_str())).collect();
        assert_eq!(lines, vec![(Speaker::Reasoning, "Let me check the shelf"), (Speaker::Agent, "Done")]);
        let message = conversation.messages().last().expect("the assistant history message");
        assert_eq!(message["role"], "assistant");
        assert_eq!(message["content"], "Done");
        assert!(!message.to_string().contains("Let me check"), "reasoning never enters wire history");

        conversation.push_answer(&Reply::with_reasoning("Second", "Thinking again"));
        let speakers: Vec<Speaker> = conversation.lines().iter().map(|line| line.speaker).collect();
        assert_eq!(speakers.iter().filter(|speaker| **speaker == Speaker::Reasoning).count(), 2, "one block per turn");
        assert_eq!(conversation.messages().len(), 2, "each answer is one history message");
    }

    #[test]
    fn a_scripted_turn_keeps_reasoning_separate_from_the_spoken_answer() {
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply { reasoning: "Checking".to_owned(), more: true, ..Reply::default() },
            Reply::with_reasoning("All good", "Checked the scene"),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "check");
        let mut turn = Turn::new();
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 4);
        assert!(turn.is_done());
        let reasoning: Vec<&str> = conversation
            .lines()
            .iter()
            .filter(|line| line.speaker == Speaker::Reasoning)
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(reasoning, vec!["Checked the scene"], "streamed reasoning grows in one block");
        assert!(conversation.lines().iter().any(|line| line.speaker == Speaker::Agent && line.text == "All good"));
        assert_eq!(conversation.messages().last().and_then(|m| m["content"].as_str()), Some("All good"));
    }

    #[test]
    fn usage_reads_the_wire_spellings_and_accumulates_without_inventing_missing_numbers() {
        let openai = Usage::from_wire(&json!({
            "prompt_tokens": 120,
            "completion_tokens": 30,
            "total_tokens": 150,
            "prompt_tokens_details": { "cached_tokens": 80 }
        }))
        .expect("OpenAI usage");
        assert_eq!(
            (openai.prompt_tokens, openai.completion_tokens, openai.total_tokens, openai.cached_tokens),
            (Some(120), Some(30), Some(150), Some(80))
        );
        let acp = Usage::from_wire(&json!({ "inputTokens": 50, "outputTokens": 10 })).expect("ACP usage");
        assert_eq!((acp.prompt_tokens, acp.completion_tokens), (Some(50), Some(10)));
        assert_eq!(acp.total(), Some(60), "the total is derived from the two halves when absent");
        assert_eq!(Usage::from_wire(&json!({ "nothing": true })), None, "nothing reported is absent, not zero");

        let mut total = openai;
        total.accumulate(acp);
        assert_eq!(total.prompt_tokens, Some(170));
        assert_eq!(total.completion_tokens, Some(40));
        assert_eq!(total.total_tokens, Some(150), "a reported total stays what the backend said");
        assert_eq!(total.cached_tokens, Some(80), "a missing cached count never invents one");
        assert_eq!(total.cost, None, "a backend report without a cost leaves cost absent");
    }

    #[test]
    fn cost_is_read_only_when_both_amount_and_currency_are_reported_and_accumulates_in_one_currency() {
        let scalar = Usage::from_wire(&json!({
            "prompt_tokens": 10,
            "cost": 0.0125,
            "currency": "USD"
        }))
        .expect("usage with a cost");
        let cost = scalar.cost.clone().expect("both amount and currency report the cost");
        assert_eq!(cost.amount, 0.0125);
        assert_eq!(cost.currency, "USD");
        let nested = Usage::from_wire(&json!({
            "cost": { "amount": "1.50", "currency": "EUR" }
        }))
        .expect("nested cost");
        assert_eq!(nested.cost.as_ref().expect("nested cost").amount, 1.5);
        assert_eq!(Usage::from_wire(&json!({ "cost": 0.5 })), None, "an amount without currency is absent");
        assert_eq!(Usage::from_wire(&json!({ "currency": "USD" })), None, "a currency without amount is absent");
        assert_eq!(Usage::from_wire(&json!({ "cost": -1, "currency": "USD" })), None, "negative cost is refused");

        let mut total = scalar.clone();
        total.accumulate(nested);
        let summed = total.cost.expect("same-currency costs add");
        assert_eq!(summed.currency, "USD", "a different currency is not summed into the reported one");
        assert!((summed.amount - 0.0125).abs() < 1e-12);

        let mut same = scalar;
        same.accumulate(Usage { cost: Some(Cost { amount: 0.5, currency: "USD".to_owned() }), ..Default::default() });
        assert!((same.cost.expect("USD totals").amount - 0.5125).abs() < 1e-12);
    }

    #[test]
    fn a_turn_with_no_limit_runs_past_twelve_replies_until_it_finishes_or_stops() {
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut answers = Vec::new();
        for index in 0..7 {
            answers.push(Reply::reading(crate::tools::TOOL_SCRATCHPAD, json!({ "state": format!("state {index}") })));
        }
        answers.push(Reply::calling(vec![rename(panel, "Left")]));
        for index in 0..6 {
            answers.push(Reply::reading(crate::tools::TOOL_SCRATCHPAD, json!({ "state": format!("after {index}") })));
        }
        answers.push(Reply::saying("done"));
        let mut backend = Scripted::new(answers);
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();
        assert_eq!(turn.limit(), None, "a fresh turn has no artificial reply limit");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 120);
        assert!(turn.is_done(), "the turn ends on its final answer");
        assert!(!turn.is_paused_at_limit(), "never paused by an artificial default limit");
        assert_eq!(turn.calls(), 15, "all fourteen pieces and the final reply ran");
    }

    #[test]
    fn continue_resumes_a_limit_paused_turn_with_a_fresh_allowance_and_keeps_its_history() {
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::calling(vec![rename(panel, "Left")]),
            Reply::calling(vec![rename(panel, "Middle")]),
            Reply::calling(vec![rename(panel, "Right")]),
            Reply::saying("done"),
        ]);
        let mut conversation = Conversation::new();
        let mut turn = Turn::new().with_limit(Some(2));
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 16);
        assert!(turn.is_paused_at_limit(), "two replies pause the turn");
        assert_eq!(turn.calls(), 2);
        let before = conversation.lines().len();
        assert!(turn.resume_at_limit(), "Continue grants a fresh allowance");
        assert_eq!(turn.limit(), Some(2), "the configured limit stays the turn's");
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 40);
        assert!(turn.is_done());
        assert!(!turn.is_paused_at_limit());
        assert_eq!(turn.calls(), 4, "two more replies ran after Continue");
        assert_eq!(conversation.lines().len(), before + 3, "no duplicate Person message was added");
        assert_eq!(conversation.lines().last().map(|line| line.speaker), Some(Speaker::Agent));
    }

    #[test]
    fn the_turn_names_the_step_it_last_dispatched() {
        // J26: the panel says what the agent is doing, and the turn is the only place that knows: a
        // read is named by its tool and a batch by the last command it dispatched.
        let (mut session, panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::reading(crate::tools::TOOL_LIST, json!({ "command": "node.rename" })),
            Reply::calling(vec![rename(panel, "Left")]),
            Reply::saying("renamed"),
        ]);
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();
        assert_eq!(turn.current(), None, "a turn that has not asked anything names no step");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert_eq!(turn.current(), None, "the first frame only asks: nothing has happened yet");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert_eq!(turn.current(), Some(crate::tools::TOOL_LIST), "the read is what the turn last did");

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 2);
        assert_eq!(turn.current(), Some("node.rename"), "and then the command it dispatched");
    }

    #[test]
    fn the_person_stop_reaches_a_process_that_owns_the_loop() {
        // A backend that runs the model loop cannot be stopped by not asking again: the stop has to
        // travel to it, and the turn says the person stopped it instead of pretending the answer
        // finished (ADR 0230).
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut backend = Streaming {
            pieces: std::collections::VecDeque::from(vec![Reply::part(vec![line(Speaker::Tool, "query")])]),
            cancelled: false,
        };
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);
        assert!(turn.is_asking());
        turn.stop();
        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 1);

        assert!(backend.cancelled, "the process was told to stop");
        assert!(turn.is_done());
        assert_eq!(
            conversation.lines().last().map(|line| line.text.as_str()),
            Some(Message::AssistantStoppedLine.text(Lang::En))
        );
    }

    #[test]
    fn a_script_that_runs_out_does_not_wait_forever() {
        let (mut session, _panel) = session();
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![Reply::saying("first")]);
        let mut conversation = Conversation::new();
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 4);
        assert!(turn.is_done());
        assert_eq!(conversation.lines().last().map(|line| line.text.as_str()), Some("first"));

        // A second turn finds the script empty and is told so instead of waiting forever.
        let mut second = Turn::new();
        drive(&mut second, &mut backend, &mut conversation, &mut session, scope, 4);
        assert!(second.is_done());
        assert_eq!(backend.remaining(), 0);
        assert!(
            conversation.lines().last().is_some_and(|line| line.text.contains("no more answers")),
            "{:?}",
            conversation.lines().last()
        );
    }

    fn panel_create_step(product: Id, name: &str) -> BatchStep {
        BatchStep::new(
            "panel.create",
            json!({
                "parent": product.get(),
                "name": name,
                "nominal_size": {"length": 700_000, "width": 500_000},
                "material": "1-1",
                "placement": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1]},
            }),
        )
    }

    #[test]
    fn a_build_turn_cannot_claim_completion_without_a_passing_blueprint_verify() {
        let (mut session, _panel) = session();
        let product = session.project().products().into_iter().next().expect("the fixture product");
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::calling(vec![panel_create_step(product, "New shelf")]),
            Reply::saying("READY: wardrobe built and done"),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "build the wardrobe");
        let mut turn = Turn::new();

        drive(&mut turn, &mut backend, &mut conversation, &mut session, scope, 12);

        assert!(turn.is_done(), "the script ended after the unverified claim");
        assert!(
            conversation
                .lines()
                .iter()
                .any(|line| line.speaker == Speaker::Note && line.text.contains("blueprint_verify")),
            "the turn requires a passing blueprint_verify: {:?}",
            conversation.lines()
        );
        assert!(
            !conversation
                .lines()
                .iter()
                .any(|line| line.speaker == Speaker::Agent && line.text.to_uppercase().contains("READY")),
            "the unverified READY claim is not accepted: {:?}",
            conversation.lines()
        );
    }

    struct PassingVerify<'a> {
        inner: crate::reads::MessageDoor<'a>,
    }

    impl Tools for PassingVerify<'_> {
        fn dispatch(&mut self, steps: &[BatchStep]) -> BatchReport {
            self.inner.dispatch(steps)
        }

        fn read(&mut self, call: &ToolCall) -> Answer {
            if call.name == crate::tools::TOOL_BLUEPRINT_VERIFY {
                return Answer::ok(json!({
                    "ok": true,
                    "verdict": "PASS",
                    "issues": [],
                    "rows": [],
                    "revision": 1,
                    "revision_moved": false,
                    "wrote": false,
                }));
            }
            self.inner.read(call)
        }
    }

    fn drive_with_passing_verify(
        turn: &mut Turn,
        backend: &mut dyn ChatBackend,
        conversation: &mut Conversation,
        session: &mut Session,
        scope: EditScope,
        frames: usize,
    ) {
        let mut door = PassingVerify { inner: crate::reads::MessageDoor::new(session, scope) };
        for _ in 0..frames {
            turn.advance(backend, conversation, Lang::En, &mut door);
            if turn.is_done() {
                break;
            }
        }
        if turn.is_done() {
            session.end_edit();
        }
    }

    #[test]
    fn a_passing_blueprint_verify_allows_completion_and_a_new_build_invalidates_it() {
        let (mut session, _panel) = session();
        let product = session.project().products().into_iter().next().expect("the fixture product");
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::calling(vec![panel_create_step(product, "Shelf A")]),
            Reply::saying("READY before verify"),
            Reply::reading(crate::tools::TOOL_BLUEPRINT_VERIFY, json!({ "blueprint": {} })),
            Reply::saying("READY verified"),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "build one shelf");
        let mut turn = Turn::new();

        drive_with_passing_verify(&mut turn, &mut backend, &mut conversation, &mut session, scope, 16);

        assert!(turn.is_done(), "the verified completion ends the turn");
        assert_eq!(
            conversation.lines().last().map(|line| line.text.as_str()),
            Some("READY verified"),
            "a passing verify on the current scene releases the answer: {:?}",
            conversation.lines()
        );
        assert!(
            !conversation.lines().iter().any(|line| line.text == "READY before verify"),
            "the pre-verify claim was withheld: {:?}",
            conversation.lines()
        );

        // A second build after the passing verify makes that verify stale.
        let mut session = session;
        let scope = session.edit_scope();
        let mut backend = Scripted::new(vec![
            Reply::calling(vec![panel_create_step(product, "Shelf B")]),
            Reply::reading(crate::tools::TOOL_BLUEPRINT_VERIFY, json!({ "blueprint": {} })),
            Reply::calling(vec![panel_create_step(product, "Shelf C")]),
            Reply::saying("READY after stale verify"),
        ]);
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "build more shelves");
        let mut turn = Turn::new();
        drive_with_passing_verify(&mut turn, &mut backend, &mut conversation, &mut session, scope, 20);

        assert!(
            !conversation.lines().iter().any(|line| line.text == "READY after stale verify"),
            "a build after verify invalidates the old PASS: {:?}",
            conversation.lines()
        );
        assert!(
            conversation
                .lines()
                .iter()
                .any(|line| line.speaker == Speaker::Note && line.text.contains("blueprint_verify")),
            "the stale-verify completion is refused with the gate sentence: {:?}",
            conversation.lines()
        );
    }
}
