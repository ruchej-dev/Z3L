# 0275. An edit whose steps are planned runs on the document and copies it once

- Status: Accepted; governs `crates/engine/src/session.rs` (`EditScope`,
  `Session::planned_edit_scope`, `dispatch_planned`, `run_in_place`) and the import of
  `app/src/document.rs`
- Date: 2026-12-10

## Context

Every command ran on a copy of the whole document (`Session::run`): the copy is what makes a command
that refuses cost nothing but its own sentence, and it is how a field's drag survives a step the
document blocks. That price is per command, and it follows the size of the *document* rather than the
size of the change.

Measured on the owner's `72.k3` (6.9 MB, 7 868 nodes, `plan/notes/K18.md`): importing it dispatches
8 193 commands, the copies take 10.0 s of the 13.4 s the person waits, and the reader — the file's
own cost — takes 0.43 s. The copies inside one edit are also pure waste: the first dispatch of an
edit pushes the state before the edit as the undo entry, and every later dispatch throws its copy
away, because the entry that undo restores is the first one.

The owner's answer, 2026-12-10, is the shape of the fix: *"не надо копировать. Импорт либо успешен
полностью, либо провален... построй план создания, потом строй"* — read the file, write down what
will be created, then build; do not build on the fly what may break.

## Decision

**A scope is either guarded or planned, and the kind says what a refusal costs.**

- **A guarded scope** is the default and what every field, every card and every drag opens
  (`Session::edit_scope`, `Session::begin_edit`, `Session::dispatch_in`). Unchanged: every command
  runs on a copy, a refusal costs its own sentence, and the steps before it stand.
- **A planned scope** is opened by a caller that has decided every step before the first one runs
  (`Session::planned_edit_scope`), which today is an import: the file is read, the plan is what will
  be created, and the creation follows it. Its commands run on the document itself
  (`Session::run_in_place` — the same registry, dependencies, fastening resolve and
  follow-the-product rule as `Session::run`, with the copy left out), the edit copies the document
  once, at its first step, and that copy is the entry `undo` restores.
- **A refused step ends a planned edit.** The step may have written half of its own work before it
  refused, so the steps before it cannot stand either: the session cancels the edit, the document
  returns to where the edit found it, and the command's own sentence is what the caller gets. A plan
  that half ran is a plan that was wrong, and a quarter of a kitchen is worse than a sentence.
- **A caller that cannot name every step in advance must not open a planned scope.** A plan is
  guarded from the other side: the steps it will dispatch are decided before the first one, and a
  step that can refuse for a reason the caller does not know is asked first — `panel.edge_banding.set`
  is asked through its own `enabled` before the import writes it, rather than caught afterwards.
- **Rejected: a journal of the document's mutations**, which would roll a refused command back
  exactly and let every scope run in place. It is the better shape for the history entry too
  (`docs/performance.md` §4.7), but it touches every mutating primitive of `model`, and the copy the
  guarded scope already takes is the whole protecting mechanism. It stays available: a journal would
  let a guarded edit become planned without the caller promising anything.
- **Rejected: one copy per planned edit and a replay of the steps that succeeded.** A restore would
  have to reproduce the ids the first run allocated (`Project::restore_from` never moves `next_id`
  backwards), so the caller's ids would survive only if the replay were exactly deterministic — a
  second invariant over every command, bought to protect a case the plan exists to avoid.
- **Rejected: giving `Session::batch` a planned scope.** Its steps would run on the trial and an
  atomic batch would copy once instead of N, but a rolled-back batch reports what it took back by
  diffing the trial against the document, and a cancelled edit diffs to nothing — the assistant's
  sentence would say "0 created" where it names what the batch would have made. That is the batch's
  own contract, and it changes in a task about the batch.

## Consequences

- An import copies the document once. `72.k3` creates its 7 868 nodes in 3.3 s where it took 13.4 s,
  and the cost of a node no longer follows the size of the scene: five imports of the room fixture
  into one document cost 104 → 107 ms where they cost 129 → 267 ms
  (`an_import_costs_the_nodes_and_not_the_document`, `docs/performance.md` §1.1).
- A planned edit's one copy is taken *before* its first command, so the entry `undo` restores and the
  work the edit needs are one value, not two.
- `Session::run` is unchanged for everything else, so no command can tell the two paths apart: the
  difference is who is allowed to promise that the steps are planned, and what a refusal costs when
  the promise fails.
- The remaining per-command costs of an import are measured and filed: the tree walk a command makes
  to find its node, and the fastening resolve that re-walks the document on every dispatch
  (`plan/debt.md` `[perf]`, `docs/performance.md` §4.1–2).
- Should a planned edit's promise ever break — a command that writes and then refuses — the document
  goes back to the state before the edit, which is the answer the owner named: all or nothing.
