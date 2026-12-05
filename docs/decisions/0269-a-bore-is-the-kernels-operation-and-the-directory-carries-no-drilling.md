# 0269. A bore is the kernel's operation, and the directory carries no drilling

- Status: Accepted; governs `docs/domain/fasteners.md`, `docs/domain/technology.md`,
  `crates/model/src/panel/hole.rs` and `crates/catalog`
- Date: 2026-12-05

## Context

ADR 0150 stated that a drilled hole is the crossing of a *drilling object* with a panel, and that a
part document carries those objects — a path with a class, a diameter and a depth — so a hardware
record would bring its own bores with it. That reading leaked the operation into the directory: a
nomenclature record could not describe a fastener without also describing the cut, and a record that
named no model would drill nothing.

The owner corrected it while O35 measured the fastener domain: **«сверловка это операция ядра и к
справочнику не имеет отношение»** — a bore is the kernel's operation and has nothing to do with the
directory.

The tree agrees with the correction and not with the older sentence. A panel's holes are
`model::derive_holes`, which clips a resolved `Drilling` against the panel's *material*, and the
`Drilling` is a geometry-boundary value — an entry point, a direction, a diameter and a depth in world
millimetres, `crates/model/src/panel/hole.rs`. Nothing in that derivation reads the directory: the
cache keys it by the panel, its placement and the objects that reach it, and a test hands it a hinge
with no catalogue at all.

## Decision

**A bore is an operation the kernel performs on a panel; the directory names only the article.**

- **The directory carries no drilling.** A kind, a set, a property or a part document of a fastener
  describes what is bought: class, articles, the series a derived number selects from, the rule table,
  the price, the picture. A property list has no drilling segment, a set has no bore, and a record may
  drill nothing at all and still be a complete record — which is what a screw with no model already is.
- **The document derives the bore from the fastener's place.** A fastener's positions come from the
  rule table and its stretch (O35); each position is a `Drilling` in the host's own frame, whose
  diameter and reach are the record's *article* numbers. `derive_holes` clips it, and the result is
  never stored (ADR 0150's other half stands: a panel keeps no drilling parameter).
- **The kernel does the subtraction.** Where a bore becomes geometry — a body with a hole, a CNC
  program's cycle — that is `param` and the geometry port's work, called with a `Drilling` the document
  built. No layer between them invents or stores one.
- **What ADR 0150 keeps.** The part document still resolves to geometry and still gives a bought thing
  its drawn body (ADR 0267: a record may have no model); its drilling attributes are no longer the
  routing to a hole, and a record without a model drills as well as one with a model.

## Consequences

- `docs/domain/fasteners.md` no longer says a detail's bores live in its part model, and the fastener
  domain needs no part document to be complete: the class, the rule table and the derived positions are
  enough, and the refusal `FastenFit` reads the same article numbers the hole would.
- A workshop's own articles drill identically whatever their model contains, so a directory of plain
  records — the starter's own dowel — is a first-class one.
- The hole is still not drawn: the shell passes an empty list of `Drilling`s to the panel evaluation
  (`app/src/scene_build.rs`, O13), and this record does not change that. It only fixes where a drilling
  comes from when it arrives: from the document's derivation and the kernel, never from a package.
- Supersedes the sentence of ADR 0150 that made a part document the carrier of drilling objects; the
  rest of that record — the list of anchored machining, the derived hole, the rule tables — stands.
