# 0285. A stream keeps its task's state in the files it owns

- Status: Accepted; governs `state-contract` (`task start|close|unstart`, `plan`) and AGENTS §6.2
- Date: 2026-12-12

## Context

`plan/` has one writer: the primary checkout on `dev` (ADR 0176, P17, P26). The rule exists for a
reason a session has already paid for — two checkouts editing one `BACKLOG.md` lost a plan line and a
source file — and it keeps the backlog, the `STATE:` line and the order conflict-free across five
worktrees.

It also made every stream's paperwork wait for the primary. Measured in I4: a session that imported
and tested for a day could not run `task start I4` or `task close I4 --commit …`; the tool refused
`start`, `close`, `unstart`, `add`, `take`, `defer`, `state set` and `file`, and allowed only
`task step` and `task note`. The stream's own branch therefore could not say which task it works or
that it is done: the plan showed `idle` all day, and the state of the work lived in the session's
memory until the primary closed the entry after the merge.

So the two halves of the plan had one writer but not one *owner*: the backlog and `STATE:` are the
plan's, while the session note (`plan/SESSION.<key>.md`) and the research note (`plan/notes/<ID>.md`)
belong to the stream that works the task. The dependency was in the verbs, not in the files.

## Decision

**A stream's own checkout writes its own two files, and the primary folds what they say into the
shared plan.**

- `cargo xtask task start <ID>` in a `stream/<key>` checkout writes `plan/SESSION.<key>.md` and
  nothing else. The entry keeps its place in `## Next`; no `[~]` marker is written into the shared
  backlog, because that file is not this checkout's.
- `cargo xtask task close <ID> [--commit <hash|HEAD>]` appends one marker line to
  `plan/notes/<ID>.md` — `<!-- z3l-closed <hash> <date> -->` — and deletes the session note. The
  research the note holds stays, and the shared plan is untouched.
- `cargo xtask task unstart <ID>` deletes the session note; nothing else moves.
- **The gate reads both**: a declared stream's live task is the `task:` line of its note (a `[~]`
  marker still counts when the note says nothing, so a plan the primary started reads as it did), and
  a task a note closes is closed for the tree that holds the note.
- **The primary folds**: `cargo xtask task close <ID>` without `--commit` takes the hash the marker
  names, marks the entry `[x]`, moves it to `## Done`, and removes the marker from the note — so at
  rest the backlog is the one home of the state, and the note is research again.
- Filing a task, `TAKE`/`DEFER`, `state set`, `phase` and the reference files (`map`, `debt`,
  `questions`, `CHANGELOG`) stay the primary's: they are the shared order and its prose, and five
  writers of one order is what the rule was written against.

## Consequences

- A stream's branch is self-consistent: its gate passes with a live note and no marker, and again with
  a close marker and no note. A session no longer waits for the primary to begin or finish.
- A merge can carry a live session note and a close marker; the primary's gate accepts both, so the
  integration session sees which task a stream is on without asking anyone.
- The fold is mechanical and idempotent in one direction: it names the hash the stream recorded and
  takes the line out. A close that the primary annotates with the merged commit still passes
  `--commit`, and that hash wins.
- The state has two homes in time and one at rest: a marker can sit in a note until the fold. A
  `[~]` marker beside a closed note, or a session note that works a task its own note closes, is a
  violation the gate names.
- What a stream still cannot do is file what it discovers. Debt, questions and new entries are the
  primary's paragraphs; a stream writes them down in its note, and the integration session files them
  (§6.1 step 4).

## Alternatives

- **Let every stream write the shared files** (drop the refusal, 20 lines): the smallest change, and
  the one this decision rejects — `BACKLOG.md` and `STATUS.md` would conflict on every integration,
  and that is how a plan line was lost before ADR 0176.
- **A journal file per stream** (`plan/streams/<key>.md`): the same fold with one more file to keep
  true, and a state that lives nowhere a person already reads. The note is where a session writes
  anyway, and the marker is four words in it.
- **A separate tool for stream state** (a second source of truth merged at integration): two states
  that can disagree, and the plan already answers what a stream works.
