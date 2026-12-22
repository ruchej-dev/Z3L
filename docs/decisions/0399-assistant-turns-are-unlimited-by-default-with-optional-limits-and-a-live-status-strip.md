# 0399. Assistant turns are unlimited by default, with optional limits and a live status strip

- Status: Accepted
- Date: 2026-12-22
- Amends: 0187 in part (budget was an artificial per-turn cap)

## Context

`crates/mcp/src/chat.rs` capped every assistant turn at `MAX_CALLS = 12` with no way to see or
change it. The cap was a token-economy protection; it now cuts a legitimate long answer off
silently, and the panel only shows a general progress sentence in the footer plus a hidden session
info panel. The owner asked to remove restrictions by default, make a turn's state and cost visible
at all times, and expose optional limits deliberately in Settings › Assistant.

## Decision

- **No default reply cap.** `Turn::new()` has no budget (`None`/zero = unlimited until Stop). A
  configured allowance is passed as `Option<u32>`; when an allowance runs out, the turn pauses
  between calls, never cuts a batch, keeps its conversation, checklist, usage and edit scope, and
  offers Continue. Continue resumes the same turn (and same user-message undo scope, preserving
  ADR 0187) with a fresh allowance and no duplicate Person line. The scope closes on a new message,
  New chat, Stop or an error.
- **Optional limits are workspace settings, off by default.** `AssistantSettings` adds
  `turn_reply_limit: Option<u32>` (1..=1000, default 12 only when the checkbox is enabled),
  `soft_token_limit: Option<u64>` (1_000..=100_000_000) and `soft_cost_limit: Option<f64>`
  (0.01..=1_000_000.0), plus the J45 `idle_timeout_secs` row (10..=3600 s, default 180 s). Zero or
  missing values mean off/unlimited; Settings › Assistant renders the new `Limits and control`
  section between Process and Consent.
- **Backend-reported cost only.** `mcp::Usage` gains an optional `Cost { amount, currency }`; a
  wire cost is read only when both a finite non-negative amount and a non-empty currency are
  present. Soft cost/token warnings are evaluated per turn when the reported usage reaches the
  enabled threshold and never stop the request; absent values stay absent (`—` / `not reported`).
- **Always-visible live status strip.** The chat footer carries a compact strip above the input
  showing the turn state (Ready / Thinking / Waiting for model / Executing step / Stopped /
  limit / error / idle timeout), elapsed seconds, replies, turn and session tokens, reported cost,
  current step, checklist summary and a single Stop control while busy (Send stays in the field row
  disabled with its reason). A bounded scrollable detail panel expands above the strip with full
  prompt/completion/total/cached usage for turn and session, cost, checklist, backend identity and
  session id; the old header info icon/panel is removed. The checklist list moves from the footer
  into the detail so it never squeezes the input.
- **Safety is unchanged.** Endpoint consent, dangerous-action confirmation, backend
  `Speaker::Error`, Stop/cancel and Escape order (pending fix → detail → findings → close chat)
  remain. A reply limit never bypasses consent and never auto-continues.

## Consequences

- `crates/mcp/src/chat.rs` owns unlimited/paused turns, `Cost`/`Usage`, and the new pause/resume
  APIs; `crates/mcp/src/openai.rs`/`acp.rs` parse optional cost through `Usage::from_wire`.
- `crates/ui/src/settings.rs` owns the limits fields, ranges, clamping and the Limits and control
  section; `crates/text/src/messages.rs` carries all new EN/RU strings.
- `app/src/chat.rs` owns the strip, detail panel, threshold warnings and Continue action; the
  existing J39 session info content is folded into the expanded detail.
- Tests prove a turn runs past 12 replies with limits off, an enabled limit pauses and Continue
  preserves the history and one undo scope, cost is parsed only with amount+currency, warnings
  show without stopping, settings default off and clamp on read, absent usage/cost is never
  invented, and both-theme ui-shots cover the live strip, limit notice and settings section.
