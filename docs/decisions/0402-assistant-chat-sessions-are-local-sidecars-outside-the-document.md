# 0402. Assistant chat sessions are local sidecars outside the document

- Status: Accepted; attachment restore amended by 0412
- Date: 2026-12-23

## Context

The assistant's transcript lived only in a tab's memory: closing the tab or the program lost the
conversation, its reasoning, tool calls and results, usage and errors (ADR 0187, ADR 0233). A maker
who builds a cabinet with the assistant wants to find that chat later, continue it, and let an agent
analyse its own errors and train of thought locally; the owner also wants no automatic upload and
no document mutation for that analysis. ADR 0028 and ADR 0187 keep conversations out of the scene
file, the undo stack, the repository and logs, and ADR 0189 keeps the key out of settings and
transcripts.

## Decision

- **Sessions live in one local sidecar store under the OS data directory** —
  `$XDG_DATA_HOME/z3l/assistant/sessions/` (fallback `~/.local/share/…`), macOS Application Support
  and Windows `%LOCALAPPDATA%` — never inside a `.z3l`, the repository, `settings.json`, `z3l.log`
  or the undo history. One directory per session holds an atomic `meta.json`, an append-only
  versioned `transcript.jsonl`, a lock file and optionally `attachments/`.
- **A session directory stores the complete structured transcript**: Person, Agent, Reasoning,
  Tool calls and results, Note, Error, checklist, turn start/end, timestamps, model/backend, usage
  and backend-reported cost, durations, outcomes (`done`, `stopped`, `limit`, `error`,
  `idle_timeout`), the active project path/name and document revision at turn start. Tool results
  are capped at 64 KiB with an explicit truncation marker; streamed answers are coalesced to at most
  one write per second and at turn end. Attachments are metadata only (name, media type, pixel size,
  byte count) by default; bytes/data URLs are never written and opt-in copying is debt for later.
- **No secrets.** The key from the environment or `agent-key`, authorization headers, cookies and
  data URLs are never serialized; endpoint URLs are stored without userinfo, query or fragment; any
  exact configured key value is redacted before writing as defence in depth. On Unix the directory
  is 0700 and files 0600. A session stores no log lines and `Debug` never prints a secret.
- **Naming priority**: an explicit human rename (locked) > the stem of the saved `.z3l` project
  (following save-as/rename while not manual) > a deterministic local title from the first Person
  message (first meaningful line, trimmed of EN/RU greetings/imperatives, ≤48 characters, fallback
  `Chat <date>`). No extra model call is made for naming. Clearing the manual name returns to the
  project stem or auto title.
- **Autosave and restore**: the shell's session store writes turn start/person, tool calls/results,
  notes/errors and turn end at semantic boundaries, fsyncing boundaries; a crash-truncated final
  line is recovered, a damaged middle line is a readable error and the file is never rewritten.
  The last active session restores into the first tab at startup without a model call, with a
  restored notice; any listed chat opens by click and continues in the same session. Wire history
  is rebuilt from finalized Person/Agent/ToolCall/ToolResult records for the endpoint backend; a
  process backend starts fresh with a prior-transcript digest. A live chat holds an exclusive file
  lock, so another tab/process opens the chat read-only and cannot append.
- **Retention defaults**: 90 days, 500 sessions, 512 MiB total; each limit can be switched off
  (`None` keeps forever / no cap). Pinned sessions are never pruned; the active session is never
  pruned. Prune runs in a background worker after the first frame, throttled after turns, and
  manually from Settings → Assistant → Saved chats; if pinned chats alone exceed a limit the UI says
  so. Deletion is explicit only, through the assistant list's inline confirmation, irreversible;
  deleting the current idle chat clears it to a new chat, and deleting is disabled while a turn runs.
- **UI**: the assistant panel has a header `Chats (N)` button opening an inline bounded list above
  the transcript with search, open/current state, inline rename, pin/unpin, inline delete
  confirmation and localized notices for restored/read-only/project-mismatch/corrupt states; Settings
  → Assistant gains `Saved chats` with the three retention controls, `Prune now` with inline confirm,
  the result sentence and the resolved store path. All labels exist in English and Russian.
- **Local analysis**: `z3l assistant sessions list|show|export` and the read-only MCP tool
  `assistant_sessions` (list/search/show/export) read the same store; JSONL and Markdown exports
  include a deterministic `Signals` block (outcomes, error classes, tool failures, repeated calls,
  durations, usage/cost). No automatic model call, upload, telemetry, document command, revision
  move or undo entry occurs. Delete and rename are not exposed through CLI or MCP.
- **Placement**: transcript types and the store live in `mcp` beside `chat`; the shell owns the
  window wiring, settings and background retention worker; CLI and MCP share one store resolver.
  No new crate, layer or GUI toolkit; the existing `App`/`Chat`/`Mcp`/`ui` boundary is unchanged.

## Consequences

- Chat history survives restarts and is inspectable locally; a maker can find, pin, rename and
  continue a build conversation, and an agent can learn from structured records without a cloud
  upload.
- The sidecar grows with use; retention bounds it and streams are coalesced, while pinned sessions
  can deliberately exceed a limit and say so.
- Transcripts contain what the person and model said (including their own pasted secrets if any);
  the store is local and owner-only, and the configured key is redacted automatically.
- A locked session opened in a second window is view/export only until the first closes.
- Continue on a process backend is a fresh process with a digest, not an exact resumed process;
  the UI says so instead of promising the impossible.

## Related

- [0028](0028-the-assistant-is-a-client-of-the-command-registry.md) — conversations never enter the document or log.
- [0187](0187-a-chat-turn-is-one-undo-entry-and-a-plan-first.md) — a conversation is not document data.
- [0189](0189-the-model-is-an-openai-compatible-endpoint-and-the-key-is-not-in-the-settings-file.md) — key homes and no key in error/log/settings.
- [0186](0186-the-mcp-crate-sits-beside-the-ui.md) — `mcp` beside `ui`, no new crate.
- `AGENTS.md` §4.11; `docs/domain/scene-file.md`; `.pi/skills/ui-design/references/surfaces-tools.md`.
