# 0413. Assistant preview images, turn caps and bounded context

- Status: Accepted
- Date: 2026-12-24
- Amends: 0402 in part (attachments keep their data URL in the local sidecar so restored history keeps `image_url`)
- Refines: 0400 in part (default reply limit 12 and default token warning 100 000 become on)

## Context

The in-app wardrobe session of 2026-12-24 showed the assistant looping without bound and
without a visual check: `render_preview` existed only on MCP while the chat wire offered no
picture, a turn had no batch/tool-call cap, the provider request sent no output-token or
reasoning bound and silently hid `finish_reason=length`, every no-argument `command_list`
repeated the guide and ids already in the system message, read answers had no chat budget,
`query materials` had no filter or paging, repeated identical reads were not guarded, decision
state was lost between tool rounds, cumulative stream snapshots grew the sidecar as
O(chunks × answer), and restoring dropped `image_url` attachments.

## Decision

- **`render_preview` is a chat tool.** The OpenAI-compatible wire lists it with the same
  `PreviewRequest` bounds (64..1600 px, PNG ≤ 4 MiB, `NO_DEVICE` refusal preserved). The chat door
  passes the shell's `Previewer`; a returned PNG becomes the next request's `image_url` content
  part as a data URL in memory, never a temp file or log line.
- **Programmatic turn caps live in `Turn`.** A turn allows at most 4 `command_batch` calls, 32
  tool calls and 16 consecutive no-batch rounds; each cap refuses readably, names the limit and
  advises reporting and asking the person, then ends the turn. Repeated identical reads and
  repeated identical batches keep their own refusals; counters are turn state and never document
  state. The default workspace settings enable a 12-reply turn pause (existing Continue
  mechanism) and a 100 000-turn-token warning; cost warning stays off by default.
- **Bounded context.** Every chat-door read answer and every wire tool result is bounded to
  64 KiB with a readable truncation refusal that tells the model to narrow or page the query.
  `query materials` gains `filter` (`text`, `class`, `sheet`, `thickness`, `cursor`, `limit`,
  default page 100 and total/offset/truncated report); no-argument `command_list` in chat is a
  compact mode report because the system message already carries the guide and command ids.
- **Generation and state.** Completion requests send `max_tokens` and a supported reasoning
  bound (`reasoning_effort: low` for DeepSeek/OpenAI reasoning families). Reasoning families get a
  larger but still bounded reply budget (`REASONING_REPLY_TOKENS` 8192, because providers count
  hidden reasoning inside `max_tokens`) while other models keep 4096 (`reply_token_budget`).
  `finish_reason=length` never ends a turn as done: the truncation becomes a visible note that
  tells the model to continue, the turn asks again inside the J54 caps, and repeated truncations
  pause at the idle guard with the Continue mechanism and outcome `truncated` (a configured reply
  limit still pauses with outcome `limit`). A chat-only `scratchpad` tool records one-line working
  state replayed in wire history, and the prompt requires a one-line state beside tool calls.
- **Sidecar is O(answer).** Streamed Agent/Reasoning snapshots are coalesced in memory and
  written once per run at a semantic boundary or turn end; saved attachment metadata keeps its
  data URL so `wire_messages` restores person and tool `image_url` parts. Keys, headers and
  secrets remain unredacted-absent from sidecars and logs.

## Consequences

- No CAD command, class, document field, `.z3l` schema or dependency changes.
- `crates/mcp/src/chat.rs` owns the turn caps, pause reasons, continuation after truncation,
  bounded results and scratchpad; `openai.rs` owns the tool list, per-model
  `max_tokens`/reasoning bound and `finish_reason`; `reads.rs` routes preview, scratchpad, compact
  mode and bounded reads; `sessions.rs` keeps stream records O(answer) and restores image parts;
  `crates/engine/src/read.rs` owns the material filter/page; `crates/ui/src/settings.rs` owns the
  defaults; `app/src/chat.rs`/`main.rs` pass the previewer and record the `truncated` outcome.
- The sidecar grows by the image bytes actually attached (bounded by the existing 4 × 8 MiB
  message limits), not by the number of stream chunks; exports keep the same local, owner-only
  privacy rules.
