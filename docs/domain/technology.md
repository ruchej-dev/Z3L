# Processing and rules

Status: domain specification, target state. This document describes how a panel is machined, where
the trades and tools come from, how drilling is derived from the hardware that causes it, and how the
placement rules a workshop works by are stored and applied (ADR 0150). Today a panel carries one
ordered list of anchored machining records and the list has one kind, a cutout
(`crates/model/src/panel/machining.rs`, ADR 0045, 0046). The crossing that turns a drilling object
into a hole is computed: `model::derive_holes` clips one resolved drilling object against the panel's
own material and the evaluation cache keys the result by the panel, its placement and the objects
(`crates/model/src/panel/hole.rs`, `crates/mesh/src/lib.rs`). The objects come from the scene's own
segments (`model::Project::holes`) and from the lines the placed models carry: the instance resolver
composes a part document's segment into the scene's frame and `engine::Session::panel_holes` takes
both, so a fastener's own model drills the board it is placed on (O39, ADR 0272). The derived hole is
not painted yet (`plan/debt.md` `[mesh]`).

The placement rules are tables already: a package carries them as `rules/<id>.json`, its manifest
names every one, and the directory checks completeness and overlap when it loads — a gap is a refusal
naming the axis and the value (`crates/catalog/src/rule.rs`, ADR 0260). A table answers by its axes'
values, the item → prototype → standard chain names which table answered, and a fastener pattern
yields its positions from the panel's own span. What an answer *does* — the instances and the
machining it causes, as one undo entry — waits for the part document (§3) and the operations (§8.5).

Related documents:

- [Nomenclature catalogue](nomenclature.md) — items, kinds, part documents and instances.
- [Panels and edge banding](panels.md) — the panel and its machining list.
- [Scene document](document.md) — the file a machining record lives in.
- [Order package](order-export.md) — the frozen copy that carries the resulting programs.

Related decisions: [0045](../decisions/0045-machining-is-an-ordered-list-of-anchored-operations.md),
[0046](../decisions/0046-machining-compiles-to-staged-effects.md),
[0094](../decisions/0094-a-class-registry-gives-the-machine-its-semantics.md),
[0149](../decisions/0149-a-catalogue-part-is-a-document-instantiated-in-the-scene.md),
[0150](../decisions/0150-machining-is-derived-and-rules-are-tables.md).

## 1. Two kinds of machining

| | Where it comes from | Where it lives | Rebuilt when |
|---|---|---|---|
| **Authored** | a person draws it on the panel: a cutout, a groove, a contour milling | the document, the panel's machining list | the panel or the record changes |
| **Derived** | hardware: a hinge's cup bore, a runner's screw holes, a shelf pin | nowhere; computed on demand and cached | the panel, the instance placements or the catalogue revision change |

The split is the reason a panel has no drilling parameter: a hole belongs to the thing that makes
it, and a panel that stored its own holes would disagree with the hardware the moment a hinge model
changed.

A fastener **drills through the line in its own model**. The line is a drilling segment of the part
document — a frame whose local `+Z` is the axis, a near bore and a far one — and the record itself
carries no bore at all: an article number is a name a shop buys, not a cut. The instance that places
the record composes the line into the scene's frame and so drills the panels its axis crosses; the
placement's own switch turns that off without touching the model or the record, exactly as K3's
«устанавливать крепёж без сверловки» does (O39, ADR 0269, ADR 0272).

## 2. Authored machining

The record keeps the shape it has: a stable `MachiningId`, an anchor (a face or an edge), typed
parameters and an ordered place in the list. The kinds the plan adds:

| Kind | Parameters | Notes |
|---|---|---|
| `Cutout` | region, depth mode | exists |
| `Groove` | anchor, width, depth, path | the width is the slot, the tool is chosen later (§4) |
| `Milling` | the panel's contour, `ItemId` of the cutter, offset | the tool is stored, because its radius is the corner radius (§4); the pass is through the board |
| `Bore` | anchor, diameter, depth | only for a hole no hardware causes; a shelf pin placed by hand. Its shape is an open question (§8) |
| `Fasten` | an edge anchor, `ItemId` of the fastener, the stretch of that edge | a row of fasteners along one end (K3's *fastener line*): it removes nothing, the positions come from the fastener's own pattern (§5) and each bore is a `Drilling` the document derives from a position — the directory names the article, never the cut (ADR 0269) |

Every kind declares its capabilities — which anchor it accepts, whether it cuts through or stops at a
depth — and the record is refused when it is stored on an anchor its kind does not accept, as the
cutout already is.

## 3. Derived machining: a hole is a crossing

A **drilling** is a value the document derives, not a record the directory stores: an entry point, a
direction, a diameter and a depth in world millimetres (`model::Drilling`). Its numbers are the
line's — a segment's diameter and reach, or a factory's blank applied over them — and its place is
the document's: a segment a person authored, a model's line composed by the instance that places it,
whatever the derivation holds. A directory carries no drilling and a record with no model drills
nothing, because the line lives in a document and never in an article (O39, ADR 0269, ADR 0272): the
previous reading — a record's article numbers drilling on their own — is what O39 replaced.

The rule:

1. every drilling is computed in world space from the place the document gives it, by the placement
   the derivation already holds;
2. every drilling is intersected with every panel **body** it crosses — the panel's own faces,
   not its nominal outline, so a hole near an edge follows the geometry the person actually made;
3. a crossing becomes a hole: a centre point in the panel's local frame, a diameter, a depth or a
   through mark, and the id of the object that caused it;
4. the hole list is ordered by panel-local coordinates, so two builds produce the same output and a
   report diff is readable;
5. the result is cached by `(panel revision, ordered instance placements, catalogue revision)` —
   a frame never computes it, and an untouched cabinet never recomputes it.

A crossing that is degenerate — tangent, grazing the face, a diameter larger than the panel — is a
diagnostic naming the object and the panel, never a silently skipped hole.

## 4. Tools

A cutter, a drill and a saw blade are catalogue items of their own kinds with their own properties
(diameter, shank, cutting length, material, life). The **machine park** is a separate package: which
tool sits in which slot, its feeds and speeds, its coolant, its entry rules. A cutter is bought once
and mounted on three machines; the park is the workshop's, the item is the supplier's.

Where the tool is referenced and where it is selected is decided by one question — *does the tool
change the shape?*

| Operation | Document stores | Tool |
|---|---|---|
| contour milling | the cutter's `ItemId`, offset | **stored**: the radius is the corner radius and the offset |
| groove, kerf | width, depth | selected at post-processing from the park |
| drilled hole | diameter, depth (from the line in the document or in the model of a placed instance) | selected at post-processing |

- A stored cutter that is no longer in the catalogue is a diagnostic that names the tool; the last
  resolved offset is the fallback, so the panel still draws and the report says what it lost.
- A groove whose width no tool in the park can cut is a **refusal with the width in the sentence**;
  the program never widens or narrows a cut to fit a tool.
- A **contour milling is a through pass**: the part is the outline inset by the offset plus the
  cutter's radius, so its corners come back with that radius and the band it removes goes to waste.
  The offset must not exceed the radius — a band that stops short of the outline would be cut free as
  a loose ring — and that is a diagnostic, never a moved cutter. A pass that stops at a depth (a
  rebate along the edge) waits for a kernel that can subtract a band with material on both sides of
  it (`plan/debt.md` `[panel]`).
- The **class is a trait of the kind**, not a property: `Saw`, `Router` and `Drill`, so a blade is
  asked for its kerf, a bit for its diameter and a drill for its point angle, and none can answer
  another's question. The directory answers `tool(id)` with the class, the kerf, the diameter, the
  cutting length, the point angle, the width one pass clears and the radius a bit cuts with,
  `drill(id)` for a record that is a drill, `drill_for(diameter)` with the drill whose diameter is
  exactly the bore's, and `groove_cut(width)` with the park's own choice — a blade whose kerf is
  exactly the width in one pass, else the widest bit that fits in `ceil(width / diameter)` passes
  (`crates/catalog/src/view.rs`). Tools are filed under the catalogue's own *Tools* section, not
  beside the profiles and cutters they were once grouped with.
- A drill **states no cut width and no radius**: the bore's width is the operation's own number, and a
  drill follows no outline. What it states beyond its diameter is its **point angle** — the cone a
  blind bore ends in — so it is the one number a bore's shape takes from the tool. A diameter no
  drill in the park has is a refusal naming that diameter and never the nearest drill: a program that
  rounded a Ø7 bore to Ø8 would drill another part.
- Cutting parameters — feed, speed, coolant, entry point, order of operations — belong to the park
  package and never to the document: the same panel goes to a second machine without its geometry
  changing.

## 5. Rules are tables

Two families, because they are two different things a workshop knows:

| Family | Owner | Example |
|---|---|---|
| **Fastener patterns** | a workshop standard, a prototype or the fastener's own item | system 32 rows on a side panel: pitch 32, 37 mm from the front edge, one row per shelf |
| **Hardware tables** | the supplier's package | a hinge: overlay × door thickness × plate height → plate, cup distance, setbacks |

Both are `RuleTable` records:

- **axes**: a property (or a derived measure such as panel thickness), held as a closed list of
  values, a grid whose ends are on it, or a continuous range a cell spans half-open;
- **cells**: a key per axis and the values the table's own `result` declares — a length, a number, a
  count, a slug of a declared list, an `ItemId`, or a set of positions;
- **validation on load**: a table that leaves a combination uncovered is refused naming the axis and
  the value; two cells claiming one combination are refused too; a cell whose result is an unknown
  slug or an absent item is refused;
- **precedence**: the item's own table, then the prototype's, then the workshop standard's, matched
  on the rule a table answers — and the card shows which table answered (the package's name is the
  loader's, because the directory keeps no package names);
- **one result, one command**: applying a table produces the hardware instances and the machining it
  causes as one undo entry, with the reason visible in the panel card.

A supplier table ships inside the supplier's package, versioned with it: it is the supplier's data,
not our code. A workshop's fastener patterns ship in its standards package, because two workshops
drill their panels differently.

## 6. No expression language

Placement, selection and supplier data are closed templates and tables. Arithmetic lives in a
template's parameters, not in a program inside a package. The one place where arithmetic over
parameters is genuinely open is the prototype's formula surface (`prototypes.md` §11); if it is
granted, one shared evaluator serves prototypes, selection and rules rather than three half-languages.
The numeric-field and assistant calculator in `units::expression` is a UI/assistant boundary tool
(ADR 0405), not document data and not an expression language inside a package.

## 7. What a report, a drawing and a program see

One derived hole list per panel, computed once per revision: the report counts holes, the drawing
places them, the program orders them. They cannot disagree, because they read one value. The order
package is the frozen copy: it names the catalogue revision, the part hashes and the tool each
operation used, and it does not move after it is written (ADR 0120).

## 8. Open questions

1. A **lone hole** with no hardware behind it — a shelf pin placed by hand: an authored `Bore` record
   on the panel, or a node whose drilling the document derives like any other? The owner's rule is
   that a panel has no drilling parameter, so this needs a decision; since ADR 0269 it is no longer
   phrased as a part document's drilling attributes.
2. Where the **entry point, order and tool change** of a program are authored: in the park package, in
   the machine's post-processor, or per operation.
3. Whether a derived hole list is ever pinned into a document (an approved program) or always derived
   with the order package as the only freeze.
4. The **kinematics** of a hinge or a runner — separate mechanism, not designed here.
5. How a **drilling** is selected and edited: it is a value the document derives from a place, so the
   question is what a person grabs — the place, not the cut (ADR 0269).

## 9. Tests

- an authored groove and a contour milling survive a save and a load, and one with a width outside any
  tool's range is a refusal, not a narrowed cut;
- a hinge instance on a door yields an exact hole set at exact coordinates, including a hole near a
  corner where the panel body differs from its nominal outline — the crossing is tested today with a
  resolved `Drilling` (`crates/model/src/panel/hole.rs`); the derivation that fills the list lands in
  the shell (O13);
- a fastener's model line drills the host panel at the model's diameter, the placement's switch
  yields no line when it is off, and one record placed twice drills two hosts at their own
  placements (O39);
- a line whose frame cannot be composed into the scene is a refusal naming the model and the line;
- the same hinge on two doors shares one resolved part and one mesh — waits for the instance node;
- a hole list is stable and ordered across two builds, and an untouched panel is not derived again;
- a fastener pattern on a side panel produces the expected positions for system 32, and a panel
  thickness outside the table's axes is a refusal naming the axis (`rule.rs`, `starter.rs`);
- a hinge table answers with the plate the supplier's table names, and an uncovered overlay is a
  refusal naming the axis and the value (`rule.rs`); the card that names the table is O23's;
- a cutter that leaves the catalogue yields a diagnostic on its panels and keeps the last offsets;
- the catalogue revision changes and the hole list of an untouched panel is not recomputed.
