# 0276. A command declares the session state it reads, and the session resolves only for those

- Status: Accepted; governs `crates/engine/src/commands.rs` (`Deps`, `CommandSpec::reading_instances`)
  and the two dispatch paths of `crates/engine/src/session.rs`
- Date: 2026-12-10

## Context

`Deps` is what a command may read besides the document it writes: the catalogue, the workshop
profile, the contact adapter, the mesh kernel — and the instances the session resolved (ADR 0149).
One of those is not a value but a *derivation*: resolving the instances walks the whole document, so
every instance's contents and every panel's fastener rows are placed in the scene's frame.

Until now both dispatch paths resolved before every command, because `Deps` promised every command a
fresh answer. The stamp that is supposed to make this cheap is the document revision, and every
command moves that revision — so the promise cost a full walk per dispatch. Measured on the owner's
`72.k3` (7 868 nodes, 8 157 dispatches): **0.6 s of the import**, for an answer exactly one command
reads, `catalogue.detach`.

The obvious fix — resolve where the answer is read — has an awkward corner. A command receives
`&mut Project` and `&Deps` at once, so it cannot ask the session to resolve: the walk needs to read
the document the command is writing. The answer must therefore be decided before the command runs,
which means the dispatch has to know whether this command will read it.

## Decision

**`Deps::instances` is an `Option`, and `None` is the normal case.** A command that reads the resolved
instances declares it — `CommandSpec::reading_instances()`, next to the `creating()` builder — and the
session resolves for those commands and for no others:

- `Session::run` and `Session::run_in_place` ask the spec, resolve when it said yes, and hand every
  other command `None`.
- A command that reads the field without declaring it gets `None` and refuses with
  `CommandError::UndeclaredResolve`, naming the missing declaration. `None` is the shape of the
  mistake that fails loudly; a stale `&Resolve` would have been the shape that fails quietly.
- `catalogue.detach` is the one command that declares it: it copies a part document into the scene,
  and the document it copies is the payload of the answer.

**Rejected: a lazy answer inside `Deps`.** A cell the command fills on first read needs `&Project`
while the command holds it as `&mut`, so it is not expressible without a second borrow of the
document, and it would put the walk in the middle of a command's own write.

**Rejected: a stamp that moves only when a node carrying an instance changed.** It would keep every
command fresh without a declaration, but it is a new document invariant — a counter every placement
change, attach, detach, re-link and class edit must keep — over a walk that only one command wants.
The walk also depends on every panel's fastener rows and on the placements above them, not only on
instance nodes, so the counter would have to name far more than its name suggests.

**Rejected: resolving once per edit scope.** It would miss a node a step of the same scope just
created, which is exactly the batch case `catalogue.detach` is useful in.

## Consequences

- The import of `72.k3` lost 0.6 s of its 2.3 s of commands (`docs/performance.md` §1.1), and the
  same share of every batch and every drag: no command pays a walk it does not read.
- A command that reads the instances is no longer a value it is handed; it is something it declares.
  A test lists the declaring commands, so a new reader is a difference someone sees in review.
- The shell still resolves once per rebuild (`Document::refresh`), and the instance card, the scene
  frame and the drilling filter read that answer: the declaration governs a *dispatch*, not a frame.
- The `enabled` check of `catalogue.detach` reads `Session::instances()` without resolving, because an
  enabled check is a pure question about the session. It therefore sees the answer the last frame
  resolved, which is what a card shows a person anyway.
