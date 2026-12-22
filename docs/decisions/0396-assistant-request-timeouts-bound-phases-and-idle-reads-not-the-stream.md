# 0396. Assistant request timeouts bound phases and idle reads, not the stream

- Status: Accepted
- Date: 2026-12-22
- Amends: 0189 in part (request deadline)

## Context

The assistant's OpenAI-compatible client configured one `timeout_global(180 s)` on its ureq
agent. In ureq that deadline covers the whole exchange including reading the streamed response
body, so a healthy streamed answer, a long reasoning pause or a sequence of tool calls longer than
three minutes was cut off by our own client. The panel showed the generic "cut the answer short"
sentence, which read like the gateway stopping the answer; the failure was not written to
`~/.config/z3l/z3l.log`, so a bug report showed only the startup lines. `Cancel` dropped the
receiver but left the blocking socket read to wait out the timeout or the provider.

## Decision

- **No total wall-clock limit on a completion.** The completion agent sets `timeout_global(None)`,
  `timeout_per_call(None)` and `timeout_recv_body(None)`. A healthy stream runs as long as it keeps
  arriving.
- **Each phase has its own bound.** Connect (including DNS/TLS) is 20 s, sending the request 30 s,
  response headers 180 s, and each transport read/write uses the per-read idle timeout for reads
  and the send bound for writes. The idle timeout defaults to 180 s and is carried by
  `AssistantSettings::idle_timeout_secs` (default 180, clamped 10..3600) through the shell to
  `OpenAi::with_idle_timeout`; J46 owns the Settings → Assistant control for it.
- **`/models` keeps its separate short bound.** The model listing uses its own agent with a single
  15 s global deadline because it is a picker request, not a completion.
- **Failures name their cause.** A silent stream reports the local idle timeout (and its bound); a
  connection that ends before the declared body reports the gateway closing the connection; phase
  timeouts name their phase; HTTP refusals keep the provider's own sentence. No sentence carries a
  key or request body.
- **Backend failures are logged.** Every delivered backend failure logs at `warn` on target
  `z3l::mcp` with the endpoint and the sentence, never the key, headers or body. A request aborted
  by the person's Stop is not logged as a backend failure.
- **Stop aborts the socket.** `OpenAi::cancel` sets the cancelled flag, drops the receiver, shuts
  down the ureq agent's connection pool (interrupting a blocked socket read) and installs a fresh
  agent for the next message; the shell's Stop also calls it immediately rather than waiting for
  the next frame.
- **The error has its own chat block.** `Speaker::Error` draws a danger-edged framed block labelled
  Error/Ошибка instead of reusing the neutral Note block.

## Consequences

- `crates/mcp/src/openai.rs` owns the phase constants, the configurable idle timeout, timeout
  classification, logging and socket cancellation; `crates/mcp/src/chat.rs` emits `Speaker::Error`
  for backend failures; `app/src/chat.rs` draws it and passes the configured idle timeout from
  `AssistantSettings::idle_timeout_secs`.
- `settings.json` gains `assistant.idle_timeout_secs` (schema version unchanged, old files default
  to 180).
- Tests in `crates/mcp/src/openai.rs` prove the agent configuration has no global/body deadline,
  a paced stream outlives its idle bound, a silent stream reports the local idle timeout, a
  truncated body reports a gateway cut, Stop closes the socket and the next request works, a
  silent `/models` hits its short deadline, and failures log at warn without the key.
- Any future provider family reuses the same timeout policy instead of reintroducing a total
  stream deadline.
