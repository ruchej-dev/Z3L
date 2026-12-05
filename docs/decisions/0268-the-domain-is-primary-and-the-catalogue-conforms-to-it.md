# 0268. The domain is primary, the catalogue conforms to it, and a construction its hardware dictates is a prototype

- Status: Accepted; governs `docs/domain/classes.md`, `docs/domain/nomenclature.md`, `crates/model/src/class.rs`
  and `crates/catalog`
- Date: 2026-11-30

## Context

Two halves of one product describe the same thing from two sides: the editor draws a piece of furniture
and the directory names what it is bought as. The owner asked which side is primary, and the question
had already produced a real defect. Measuring the tree and K3's documentation found the failure mode
of answering it the other way round:

- **K3 holds one fact in four places.** What a thing *is* lives in `FurnType` (a numeric code assigned
  by the vendor), in the record's «Тип материала», in the folder it is filed under, and in «область
  применения»; how it *mounts* lives both in an `AccPlace` number on the record and in four separate
  commands with four separate gestures.
- **We drifted the same way within one task.** O17 built a phantom for a bought bar from the record's
  *stock* length, so procurement leaked into geometry: a 0.6 m rail was drawn as its 2 m supplier bar.
  The owner's rule settled it in a sentence — any linear stock is built by the fact of its application,
  and the purchase length enters only the price and the purchase.

## Decision

**The type layer is ours and primary; the document and the directory are two peers that speak it.**

- **Three layers, one language.** (1) The **domain**: `model::class` and `docs/domain/classes.md`, the
  closed registry of what exists and the traits that decide behaviour, plus the rule tables of ADR 0260.
  (2) The **document**: this piece of furniture — geometry, placements, machining, a class per node and
  a reference to a record where the build names a real article. (3) The **directory**: which article a
  workshop buys for a type — kind and schema, typed properties, price and its provenance, the model,
  external keys. The document produces the furniture; the directory produces its identity and its
  supply; the domain produces the meaning both use.
- **The seam has two tests.** "What is this and what may be done with it?" is answered by the domain,
  with no package loaded. "Which board is it, what does it cost, where is it filed, what does it look
  like?" is answered by the directory, with no document open.
- **A package may not add meaning.** A record is classed and typed; it cannot introduce a class, a trait,
  a rule or an operation. A workshop's own taxonomy is carried by folders, kinds, aliases and external
  keys, and a package whose class this build does not assign is refused by name (ADR 0267).
- **Every fact lives in exactly one of four places.** A **class or trait value** when a *rule* differs —
  a bent panel is not nested, an inset foot sits on an edge. A **property** when it is a number or a word
  the workshop chooses — thickness, diameter, article, price, cut multiple. A **mechanism** (a rule
  table) when the composition follows from numbers — a hinge from a cup, a plate and a cap by facade
  thickness, overlay and angle. An **alias or external key** when it is only a word.
- **Geometry is never an entity.** A curved or non-standard panel is an outline of the same class; a
  kerf, a groove, a cutout and a milling are operations of the panel domain, and a bevel is the shape of
  an end. The test: if it can become a node of the tree, or it needs a purchase rule of its own, it is a
  domain; otherwise it is a property, a shape or an operation of something that already exists.
- **A bought thing is a record plus what the document does with it.** A fastener is a record and a run
  over the panel it crosses, and never a body; a fitting may be an instance with a model from the
  user's library; a linear thing is cut to the length its application asks for, and the record supplies
  the metre, the multiple and the price.
- **A construction its hardware dictates is a prototype, not a class.** A drawer's construction follows
  its runner and a door's follows its hinge: shipping drawer variants as code makes them dead weight the
  day that runner leaves the market, and the next runner would need a code change. Drawers and doors are
  therefore recorded prototypes whose parameters are the mechanism's own numbers (ADR 0192), authored by
  a workshop; the task is filed as a Q entry.

## Consequences

- The catalogue work O17 and the study O34 wait in `## Next` until the next domain is described; the five
  commits O17 landed (a record's class, the starter's support and pipe, the phantom, a class on the
  inserted node, the fittings and linear part rows) stand on the seam this record draws.
- The phantom O17 gave a linear record must go when that task returns: a class that buys by the metre
  takes its length from its application, and a stock length never becomes a box in the scene.
- A domain is "described" by five checks, written once in `docs/domain/classes.md`: its classes carry the
  traits that are rules, its commands are one undo entry each, the impossible is refused in words, the
  reports read it without guessing, and its catalogue slice is thin and comes last. The order is the
  fastener first (O35), then the measured domains one at a time.
- The registry stays append-only and owner-approved row by row (ADR 0094): this record explains where a
  row belongs, not who grants it.

## Related

- [0094](0094-a-class-registry-gives-the-machine-its-semantics.md) — the registry and its traits.
- [0192](../domain/prototypes.md) — the prototype a recipe instantiates.
- [0255](0255-a-kind-composes-property-sets-and-a-record-is-filed-in-a-folder.md) — the kind and the
  folder a record is written against.
- [0260](0260-a-placement-rule-is-a-closed-table-with-declared-results.md) — the mechanism as a table.
- [0267](0267-a-record-carries-the-class-of-the-thing-it-is.md) — the class a record carries, and the
  model it may not.
- [0149](0149-a-record-carries-its-part-document.md) — the model, which lives in the user's library.
