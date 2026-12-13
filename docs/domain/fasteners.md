# Fasteners

Status: **the record landed (K13) and the authoring surface with it (U159): a fastener line on a
board's end names the board it stands against and becomes the joint, the joint's own rule and its
contact patch are picked on the card, and a joint is selected by its own id. What is still missing is
a gesture that authors a joint from two surfaces picked in the viewport, and the per-detail choices,
which wait for the catalogue.** Where this
file says *measured*, the tree or a run showed it; where it says *proposed*, only the conversation
did. The class row `50.13` and the domain checks are in the tree (`docs/domain/classes.md` §5.1,
§7.5); everything built on the connection waits for its own entry.

Related documents:

- [Semantic classes](classes.md) — the class registry, `50.13` and the five checks a domain answers.
- [Processing and rules](technology.md) — machining, the rules a workshop works by, ADR 0150.
- [Nomenclature catalogue](nomenclature.md) — items, kinds, part documents and instances.
- [Panels and edge banding](panels.md) — the panel, its edges and its machining list.
- [Order package](order-export.md) — the tables a shop reads.

Related decisions: [0094](../decisions/0094-a-class-registry-gives-the-machine-its-semantics.md),
[0095](../decisions/0095-the-order-package-is-a-published-snapshot.md),
[0150](../decisions/0150-machining-is-derived-and-rules-are-tables.md),
[0191](../decisions/0191-the-inspectors-first-seven-findings.md),
[0260](../decisions/0260-a-placement-rule-is-a-closed-table-with-declared-results.md),
[0268](../decisions/0268-the-domain-is-primary-and-the-catalogue-conforms-to-it.md).

## 0. The question in one paragraph

A fastener is the smallest thing a workshop buys and the thing a drawing is hardest to read: a screw,
a confirmat, a dowel, a biscuit, a cam, a double connector with its rod and barrels, a VB connector
pair. The program must know what such a thing is, where it goes, how many a joint takes, which parts
one joint uses and what the shop must buy — without the maker registering a record per length, per
plug and per rule variation. This file fixes the vocabulary that makes those answers derivable, the
places where the prior art forces a hand decision today, and what of it ships now.

## 1. Terms

- **Type** — the record (later its prototype) a workshop buys: its class, its articles, the *series* a
  derived number selects from, the default layout rule, the plug family and the shifts. One type
  covers many sizes.
- **Detail** — one part of a type: a record plus the numbers that place it (a shift as a fraction of
  the panel's thickness, an angle). A connector's screw and nut, a rod and a dowel, are two details of
  one type. A detail's *part model* carries the drilling segments, so the bores are the part's
  (ADR 0150).
- **Series** — the declared set of sizes a record is bought in (`length` 40, 50, 60, 70 mm, and a
  step). It is data of the record's kind, and it is what a derived number selects from.
- **Connection** — the document's own record: the panels a joint joins and the surface each one
  contributes (an edge or a face), the span or the count, the layout rule for this joint, and the
  per-detail choices. **Authored.** One connection is one set of physical parts.
- **Line** — a run of fasteners on one panel's end (or, free, in space): the positions along it and
  the bores it leaves. **Derived** from a connection; the CNC program and the machining report read
  lines, and a person does not edit one.
- **Layout rule** — the pattern a line is built by: the pitch, the setback from each end, the count or
  the maximum spacing, the alignment. A closed table with declared results (ADR 0260), owned by a
  record, its prototype or the workshop's standard.
- **Plug** — a covering record set into an *exposed* face over a fastener, chosen by colour. Its
  presence is derived from the assembly, not from the type.
- **Free line** — a line with no edge behind it, placed in space and boring whatever panel's face it
  names. A sibling kind of the end line, never a property of one.

## 2. The prior art, and where we diverge

Studied as behaviour only, clean room (`AGENTS.md` §4.6). K3's pages, read 2026-12-05: «Крепёж
панелей», «Свойства типов крепежа», «Свойства деталей крепежа», «Добавление типа крепежа»,
«Добавление правил расстановки крепежа», «Установка крепежа», «Добавление линейки крепежа или
ручного крепежа», «Выгрузка панелей», «Классификатор мебельных элементов», «Анализ», «Информация о
линии свободного крепежа», «Поиск пятен контакта», «Заглушки крепежа», «Пример создания
комплектующего креплений».

What it holds, and what we take:

- **A line is a record on a contour element** — `TFix`: the contour (`PathID`: the panel's, a
  cutout's, a boss's), the element, the shift from its end, the length, the type, the mask. Taken: our
  `Machining` with an edge anchor is the same record.
- **The mask** — from the end or the start, a mirrored axis, *use the contact patch*, *no drilling*,
  *no plugs*. Taken: the contact patch is the prior art's name for what we called "the panel behind",
  and it is a named concept with a tolerance, not geometry to invent.
- **The rule belongs to the type and the line names one**, `0` meaning the type's default
  (`FixOrder`, command 21 `Array[7]`). Taken, one step further: a joint may name its own rule without
  touching the catalogue.
- **A detail's bores live in the detail's part model.** *Not* taken: the owner's correction of
  2026-12-05 — a bore is the kernel's operation and has nothing to do with the directory (ADR 0269).
  The directory names the article; the document derives each bore from the fastener's place and the
  kernel subtracts it.
- **Two lines are two kinds**: «80 04 Линия крепежа торца» and «80 05 Линия крепежа свободная», with
  the objects `72` and `71`. Taken: the free line is its own kind.
- **A screw needs a line, a bolt does not** («винту линия крепежа не нужна… в заранее сделанные
  отверстия»). Taken as the *no drilling* switch on a connection.
- **Plugs are a detail of the type**, chosen per line or auto-picked. Not taken: a plug's presence is
  a fact about the assembly (§3, S3).
- **Analysis is geometric only** — intersections, over-size, banding on ends, crossing fastener units,
  a drilling that is not perpendicular. Not enough for us: our refusals are the domain's (§5).

Where it is too stiff, and what we do instead:

1. **A size is a record.** `FixDetail` names one item, so every rod length is another item and another
   type, and the catalogue grows with a number the program already computes. Ours: a detail names a
   record and its **series**; the derived number picks the member.
2. **A shared part is unrepresentable.** Two coaxial connectors each name their own bolt, so the shop
   is told to buy two. Ours: the connection owns its details, and a detail may be `shared` across the
   groups of one joint, counted once.
3. **A plug depends on the assembly, not on the type.** Ours: derived from the face's exposure, with
   an override for the odd case.
4. **A one-off rule means editing the catalogue.** Ours: a connection names its rule, defaulting to the
   type's.

## 3. The scenarios

**S1 — two shelves on opposite sides of one upright, joined by a double connector.** The rod crosses
the shelf's edge, the upright's face and the other shelf's edge; the barrels sit in the two shelves.
One connection names the three crossings and its details; the rod's length is derived
(`shelf₁ + upright + shelf₂`, plus the barrels' reach) and the series picks the article. Two lines are
derived, one per shelf, and one purchase line carries the rod. Nothing is registered per length.

**S2 — a coaxial VB pair sharing one bolt.** One connection, two groups; the bolt is one detail marked
`shared`, the barrels are one per group. Two lines, one rod counted once.

**S3 — a plug on an open face, and none where a board covers it.** The face is *exposed* when no other
panel's body touches it and no front closes it. The connection says `plug: auto | never | an article`;
`auto` derives the plug's presence from exposure, so adding the neighbouring upright drops the plug
and its purchase line without an edit. A cover chosen by hand survives the assembly changing.

**S4 — a rule changed on the fly.** The card shows the rule as `as the type` or a chosen one, per
connection. A one-off never creates a record and never touches the catalogue; the workshop's numbers
still come from its own package through the owner chain (record → prototype → standard).

**S5 — what a maker meets, and what answers it.** A run that does not fit its edge (`FastenSpan::along`
already refuses it); a rod longer than the series (`length` against the stack, refused in words); a
bore that leaves no wall (the rule table's `min-wall`); two connections crossing in one stack (an
inspection finding); a plug on a face that is covered (a warning, because the part is wasted); a
connection whose panel was deleted (a diagnostic, and the record kept).

## 4. What is refused, and the number each computes from

- **The run past the end** — `FastenSpan::along(available)`, the command's own answer
  (`crates/model/src/panel/machining.rs`).
- **A bore the board cannot carry** — the record's `diameter` against the host's thickness with a
  `min-wall` margin. No prior art gives the number and no profile field holds it, so it belongs to the
  fastener's own rule table (4 mm a side in the starter, ADR 0260).
- **A fastener longer than the stack it crosses** — the record's `length` against the host's
  thickness plus the **engagement**: the depth the workshop bites into the panel behind it (the
  owner's rule of 2026-12-05). The engagement is a result of the fastener's own rule table, so a
  workshop that bites 15 mm says so once. When the panel behind is found and is thinner than the
  engagement, its own thickness is what the length may reach; when none or several meet the edge, the
  sentence names the host alone. A record's `length` therefore has to be the reach it buys — an
  article that counts its head inside the nominal length declares the usable length instead
  (`docs/domain/nomenclature.md` §…).
- **A record that is not a fastener** — the record's class and the rule family, never a code compared
  with a literal outside a test.
- **A class that forbids that surface** — the attachment trait, owed by the hardware domain; until it
  lands, the class carries `host` and nothing finer.

Every one of these is computed from the derivation the report reads, so the editor and the order
package cannot disagree about what was refused (`docs/domain/classes.md` §5.1 check 3).

## 5. The connection in the document

- The connection is a **project-level record, not a tree node**: stable `Id`, no `Placement` of its
  own (its frame is the surface it is anchored to), one command per act, one undo entry, selectable by
  id, and named by the panels it joins. Proposed and accepted 2026-12-05.
- **Deleting a panel** keeps the connection and reports it as a diagnostic; a dangling record is never
  silently dropped (§4.5: no silent data loss).
- **Copying a pair** carries the connection with the copy; copying one panel does not, because the copy
  would share the other panel's iron.
- **One writer.** The panel's card shows the derived lines and offers the way to the connection; it
  never edits a line directly, since that would be a second writer of the same holes (ADR 0150).

## 6. The reports

- The **machining report and the CNC program** read lines: an operation, a position, a depth, per panel.
- The **purchase list** reads connections: one row per part of one connection, with the count, the
  article and the price. A shared detail is one row, not two.
- The **fittings table** selects by `level = Fitting` today and a connection is not a node, so the
  order package gains a table whose row is a joint. That is a change to the published contract
  (ADR 0095) and needs its own entry.
- The **inspection** gains the fastener's own codes: a bore that leaves no wall, a rod that does not
  fit its stack, two crossings in one place, a wasted plug. The first seven findings are ADR 0191's.

## 7. The free line

A line with no edge behind it — a hinge cup's screws, a runner's — is a sibling kind, not a variant of
the end line: `Fasten` under an edge anchor is the end line today, and a free line needs a record
placed in space, a command, a gesture and a report row of its own. Where such an object lives in the
document is the open question K10 holds; the classifier's `80 05` beside `80 04` is the shape it
should take.

## 8. What ships when

- **Landed with O35 (the catalogue and the domain):** the class row `50.13` (`6f7f91f`); the domain
  checks in `classes.md`; the record's rule name, `min-wall` and `engagement` as kind data; the derived
  positions; the purchase line for the one-sided run; and the two refusals `FastenFit` computes — a
  bore with no wall and a fastener longer than the stack.
- **Landed with K13 (the application):** the connection as a project record (`model::Connection`), its
  commands (`connection.create`, `fastener.set`, `joints.set`, `span.set`, `rule.set`, `plug.set`,
  `patch.set`, `remove`), the derived lines and bores (one placement shared with a panel's authored
  row), the layout rule per joint (its own table, then the record's, then the workshop's), the contact
  patch as the stretch a run covers (`Project::connection_interval`, K3's «пятно контакта»), the
  `joints` table of the order package, and the findings `connection_lost`, `connection_stack` and
  `connection_patch`.
- **Landed with U159 (the surface):** the card's fastener row names the board it stands against and
  the line becomes the joint in one `connection.join` (the line removed in the same revision), the
  boards offered are the ones the end really meets (`Project::standing_against`), the joint's row
  picks the rule it is laid by and the contact patch, and the derivation, the card's count and the
  order package read that rule (`Catalogue::fastener_positions_by`). A joint is selected by its own
  id: the selection keeps it beside the nodes, a click on the fasteners it places names it, and the
  card shows the host board's card with the joint named (ADR 0295).
- **Still owed:** a gesture that authors a joint from two surfaces picked in the viewport; the plug
  from exposure (`Code::ConnectionPlug`); `fasten_fit` over a joint; and the per-detail choices, which
  need the catalogue to carry a type's details.
- **Later:** the free line; plugs as their own covering record, chosen by colour; a workshop's rule
  overrides beyond the standard owner.

## 9. The owner's answers (2026-12-05)

- One row `50.13` «Крепёж» / `fastener` for a screw, a confirmat, a dowel and a biscuit; the cam
  connector keeps `50.05`.
- A fastener sits on an end (the contour) as a run, and as a **free line** in space it fixes a hinge
  cup or a runner to a panel's **face** — hence the row's host names `10.2` beside the three panels.
- The count is derived where the report reads it; the run is a purchase line of the panel it is
  drilled into and never a second parts line.
- The connection is a **project-level record, not a node** (this file, §5).
- The design lives here, not in the task's note; the connection is its **own entry** of the
  application stream, and O35 keeps the class, the refusals and the purchase line.
