# 0359. The primary checkout on `dev` merges, and the application stream works in `z3l-wt/core`

- Status: Accepted; governs `plan/STATUS.md` (`STREAMS:`), `AGENTS.md` §6.2 and the `dev` worktree
- Date: 2026-12-20

## Context

`dev` is both the branch every stream merges into and the working checkout of the application
stream, so the two jobs fight: while a task is in progress on `dev`, the other four streams cannot
merge their finished work into it without landing on top of that task's changes, and the merge
session waits for the task to close. The other streams live in their own worktrees; the application
stream alone did not — it worked in the primary checkout on `dev`.

`state-contract` already supports a declared stream working in a `stream/<key>` worktree: its task
state lives in its own `plan/SESSION.<key>.md` and its research notes (ADR 0285), and the primary
folds the close marker into the backlog after the merge. No code in the plan tool changes what the
primary is: it owns `STATE:` and `## Now`, and files a stream cannot write stay its.

## Decision

**The application stream is declared as the `core` stream in its own worktree, and the primary
checkout on `dev` becomes the merge center that works no task.**

- `z3l-wt/core` is a worktree on branch `stream/core`; the `STREAMS:` line of `plan/STATUS.md` gives
  it the area letters the primary owned before: `core=A,B,C,D,E,F,G,H,K,M,N,P,R,S,T,U,V,W,X`.
- The primary checkout keeps what it always had: it is the one writer of `plan/`'s shared files,
  it takes a task from `## Next` into `## Now`, folds a stream's close marker into `## Done`
  (ADR 0285), merges every finished stream into `dev` with `cargo xtask ci` green, and adds the
  `CHANGELOG.md` line and the ADR index row with the merge.
- The primary stream owns no phase: its `STATE:` stays `state=idle task=-`, `## Next` opens with
  `Nothing is scheduled`, and its queue is still `## Now` — the tasks the streams work. A session in
  the primary checkout integrates; it does not start a task.
- The tool is unchanged: `core` is a declared stream like `agent`, `catalog`, `prototypes`, `render`
  and `import`, and `cargo xtask task start <ID>` in `z3l-wt/core` writes `plan/SESSION.core.md`.
  The key is `core`, not `app`, because `state-contract` reserves `app` for the primary stream.

## Consequences

- A stream can merge into `dev` while another task is being worked: the merge center has no live
  task of its own to disturb. The application stream starts and closes its task in its own checkout
  like every other stream (ADR 0285), and the integration session folds it in after the merge.
- The merge center's plan says no work is scheduled on it; the order it is asked about lives in
  each stream's note and in `## Now`. `cargo xtask status` lists seven rows: the primary `app` row
  idle and six streams.
- Additive to ADR 0176 and ADR 0285 rather than a supersession: one line keeps one writer, and a
  stream keeps its task state in the files it owns. What changes is that the application stream is
  one of those streams, not the primary itself.
- `task take` on the primary is how an entry of `## Next` joins `## Now` for any stream, including
  `core`; `cargo xtask task <ID>` still prints the report from any checkout.

## Alternatives

- **Keep the application stream on `dev` and ask streams to wait** — the situation before this
  record: the merge of finished work waits for whatever task is open on the primary checkout.
- **Make the primary stream a declared stream in the tool** (change `PRIMARY`, `SESSION.md` naming
  and the rules that name `app`) — a much larger change to `state-contract`, and it would leave
  the merge center with no stream of its own to write the shared plan. The tool's primary *is*
  the merge center; naming it `app` in code is a label, not the job.
- **A second checkout on `dev` for the merge** — git refuses to check out one branch twice; the
  merge center can only be the primary checkout.
