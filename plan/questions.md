# Open questions

Decisions waiting for the owner. Kept out of `STATUS.md` so the start of a session stays short; read
this file only when a task touches the question.

- Folder naming, version statuses and the draft-to-production transition in the order registry.
- What API the material and order programs expose locally (CLI, socket, HTTP), and whether they ship
  with Z3L or stay external.
- Whether reference retrieval (catalogues, norms, past jobs) is needed, and in what form.
- Voice input and output: which platform or service, if any.
- The orientation widget has no keyboard or menu equivalent; decide whether the six views deserve
  shortcuts before the list grows.
- Around Y = ±90° the Euler fields are gimbal-locked: editing X or Z moves the other angle. Confirm
  whether the card should show a gimbal warning or switch to a quaternion readout there.
- Double-click enters one container level and Escape leaves it. Confirm whether the tree should also
  show and toggle that open state, or stay an always-expanded explicit path.
- Open containers are view state and reset when the session starts. Confirm that this is preferable
  to persisting them with the workspace.
- Orbit is now on MMB (Shift+MMB pan, Ctrl+MMB zoom), LMB is selection. Confirm the wheel should
  remain a zoom duplicate of Ctrl+MMB.
- An included band on one tangent segment steps the core at the joint with its neighbour. Confirm the
  step is acceptable in practice; if not, revisit before changing the core offsets.
- At a sharp joint between two included paths with different thicknesses, the model uses butt
  connectors and leaves the step as-is. Confirm whether later-band coverage should replace it.
- Whether a camera or light node is an ordinary tree child or a separate scene collection.
- The future material database schema stays open; see `docs/domain/materials.md` › Open questions.
- Icons (ADR 0055): whether one semantic accent token joins the one-ink rule for the "result"
  fill/stroke and toggled-on view buttons, and if so whether it covers every result or only
  creation/edit results; whether 20 pt tool buttons fit the current 16 pt row height or the set keeps
  16 pt everywhere and relies on tone alone; and whether `assets/README.md`'s "a shared drawing is two
  files" rule survives the icon alias table.
- `Project`'s mutations are one command per attribute (`panel.resize`, `panel.material.set`,
  `panel.edge_banding.set`, …), so a new panel attribute edits `model/panel`,
  `model/project/panel_cmds`, `engine/panel_cmds`, `engine/commands`, `engine/lib.rs`, `ui/panel_card`
  and often `ui/palette` — seven files in three layers, against the refactor's three-file locality stick
  (F4 in the S7 audit). One `Project::apply(Change)` value per area would collapse the engine side to
  one module and the UI to one card, at the cost of rewriting every command or keeping the stable ids
  as thin wrappers over the change values. Decide before M8 puts hardware commands on the same pattern.
- How a workshop-made part is decomposed for production. `10.15` tamburat and `10.16` bent panels
  (ADR 0217) are classes because the shop assembles them, and `supply = shop` keeps them counted once
  and out of the cutting list. Whether their components travel as a recipe on the object — the two
  8 mm skins and the rails, expanded by the exporter — or as ordinary sheet parts in the tree is not
  decided. The class rows do not change either way; the production mechanism does. The owner left it
  to practice after the first real tamburat order.
- The host rule of ADR 0094 and the approved table disagree: the record says a variant's `host`
  must contain its type's, while `50.03.03` undermount runner narrows `50.03` to `10.3` and drops
  `10.10`, which is what an under-drawer runner physically does. T2 follows the table and the model
  test now rejects a variant that *widens* its host instead. Confirm the reading, or restore the
  record's wording and give `50.03.03` the type's hosts back.
- The prototype's open decisions (`docs/domain/prototypes.md` §11): which formula surface a parameter
  may use (arithmetic and min/max only, or also conditions and table lookups); whether a split's
  threshold belongs to the workshop standard, the prototype's own parameter or both, and whether its
  children are named left/right or 1..n; and whether a fit-out's minimum width may steer the split.
  The standards' home is the workshop-profile question above.
- The room and the props around a product — a window, a curtain, a plant, a rug, pillows — are they
  imported from an asset library, modelled in Z3L, or does a catalogue image keep the furniture on a
  studio backdrop? The example the owner points at is about half props, and no tracer draws them
  without geometry.
- The area pull's target (G4): the Extrude cell arms it on the *selected* drawing, because that is
  where the cell was pressed. SketchUp's push/pull needs no selection — the pointer names the face of
  whatever drawing it is over. Reading the pointer's drawing instead is a mode whose target is not the
  selection, and it changes what the cell means for every other payload; confirm the narrower reading
  or ask for the pointer-driven one.

- A front's mounting form — overlay, inset, half-overlay — is not document data: the hinge class
  carries it and the door does not, so the inspector cannot tell a flush overlay door from an inset
  one and `door_gap` reads every front as an overlay. Confirm whether the mounting form belongs on
  the door (a reserved property or a class variant) before the rule stops guessing (J9).
- A catalogue of a million records: does the directory keep one file per record with a package
  index beside them (O30's shape, and ADR 0158's diffable folder), or move to one table per
  package once the load of a million records is measured? The index keeps the folder diffable and
  the poll cheap; a table would make the load cheap too and the diff unreadable (ADR 0257).

- A baked mesh keeps no history, so a cut body cannot say what cut it and `object.boolean.remove` has
  nothing to take: the operation is the body and undo is the way back (ADR 0266). A readout would need
  a session-side step list and a place to draw it. Confirm whether a workshop needs to see the cuts a
  mesh carries, or whether a cut body reading as a plain body is the answer (W2).
- A hanging rail is a `20.06` part cut from linear stock, while K3 sells it as a `сборочная единица`:
  a bought profile and its fastener, one assembly with a price, installed between a panel and a
  profile or into a niche of a wardrobe rather than into "a cabinet" (X144's note). Two shapes follow
  from that and they are not the same change: the rail becomes a fitting-level row counted and priced
  as one bought set, or it stays a cut length whose fastener is a catalogue record the way a hinge's
  is. Its `host` also names a container class because that is all the registry can say today, while
  K3 attaches it to a panel, a profile or a niche — the `attachment` trait of O31 would say that
  instead. Confirm which shape prices and checks a rail before a build reports one.

- A K3 project: does `File > Import` add it to the open document as a model does (one undo entry,
  the document keeps what was there), or is it `File > Open`, which replaces the document and asks to
  save first? The import path is cheaper and stays undoable; the open path is what a maker holding a
  project file reaches for, and it would have to answer for the scene file's own settings (K9).
- A drilling object's home in the document: a node kind of its own in the tree, placed and turned
  like any object, or a mounting segment stored on the fastener it belongs to? K3 authors the first —
  a segment names the axis and its attributes name the bores, and the same segment drills a shelf and
  the side behind it — while our `Drilling` is resolved from a source node and our panel keeps no
  holes of its own (O10). The node is the shape a maker can move, copy and see; a property on the
  fastener would keep the tree quiet but would make "drill here, no fastener" unwriteable, which is
  the «по месту» case the wiki names (K10).
- K9: a K3 unit's kind is in the file, its `FurnType` is not (unless it is a board, whose position
  code 11/12/13/14 gives it). Every unit block states `+25` = 61 board, 65 rail, 66 profile, 68 hinge,
  69/70/71 fixing, 72 hanger, and `+27` = the material or the bought record; the shop's catalogue,
  where a unit type carries its `FurnType`, is not in the project and no export of it exists. Confirm
  that a table of *our* keyed by the file's kind — `68` → `50.02`, `72` → ?, `69`/`70`/`71` → `50.05`
  or unclassified, `65` → `20.06`, `66` → unclassified — is what the import should use for the units
  that are not boards, or that they stay unclassified until the catalogue is read.
- Is `72.k3` a scene or a catalogue? Measured 2026-12-05: it carries three pools of 64 blocks, 2860
  element names, 1077 prototype recipes, 163 catalogue links and a 4.3 MB tail of element definitions
  with their toolpaths, while the only node stream that ends on section six is a table of 43 element
  models whose leaves name no block in the pools. So no scene tree was found, and K3's own export
  tool refuses the file the same way. If it is a catalogue, the task is to read it as one (and say so
  in the file manager); if it is a scene the owner works in, the cheapest decode is a small 7.4 scene
  — one board, or this cabinet saved from the 7.4 build — to differentiate against the 7.6 fixtures
  (K12).

- O39's Done asks that a model's line with a zero axis be refused, and a segment cannot store one: K10 made the axis the placement's local `+Z` (ADR 0024) and `Placement` refuses a non-unit rotation, so the state is reachable only through a frame that cannot be composed into the scene. The guard and its sentence exist in `line_at`, and the test drives the refusal through an uncomposable frame. Confirm that the guard is what was meant, or name the malformed line this build should refuse.
- The drill's axis in the common case (X147). Shift now keeps the second click on the world axis the
  hand points along, so a perpendicular hole is a mouth click, Shift, a move "up" or "down" on screen
  and a second click — three gestures and a direction to remember. The shortest useful hole is one
  click on a face and the axis that face's own normal pointing into the material, with the second click
  spent only on saying "not perpendicular". The shape was left as the owner reported it — ortho on a
  drawn line — because the report names the lock and not the normal; confirm whether the face's normal
  should be the default axis, with the drawn line for everything else.

- How a bore is painted (`plan/debt.md` `[mesh]`, K10). A drilled hole is derived and never drawn, and
  the viewport evaluates a panel with no drillings, so a scene with holes shows none of them in 3D —
  which is what a person asked to look at a hole runs into first. The three shapes the debt names are a
  marker on the mouth, a decal on the face, or a real boolean per hole in the panel's body; the last is
  exact and costs one kernel step for each of a door's dozen holes, and the first two say where the
  hole is without cutting it. Name which one a maker should see, and whether a through hole must show
  on the far face.

- "Any segment can become a drilling by its attributes" (K10, O13). The owner's domain statement,
  2026-12-08: a segment of the scene becomes a drilling when the drilling's attributes are set on it,
  which is how K3 authors one. `plan/debt.md` `[panel]` already names the class row as the owner's
  decision; the two shapes are (a) a class row (`docs/domain/classes.md`) that turns an `Object` with a
  path payload into a drilling while the tree keeps one node kind, and (b) drilling attributes on any
  segment node, the node's kind following from them, which makes the segment's own frame the axis and
  lets one node be a guide before it is a hole. Confirm which one carries the attributes a report
  reads.
- The drilling line's bores by role or by place (U131). The owner says the card names «основное» and
  «ответное» — the main bore in the end of the panel being attached (Ø5 for a confirmat), the response
  in the face of the adjacent panel (Ø7) — and ADR 0272 chose the opposite spelling: near and far by
  where the axis crosses, because a role can lie. The proposal is to store the roles and let the
  derivation decide the panel each lands in: the main bore goes to the panel the axis enters through an
  end, the response to the panel it enters through a face. Confirm that this rule is the shop's, and
  what the card should say when both crossings are of one kind (two faces, or two ends).

- A line's length against its bore's depth (U131, U132). The owner's shape makes the segment's length
  the main bore's depth, which is right for one hole per line and wrong the day a line is a row of
  holes with a length of its own (K3's line of holes). The proposal is to store both and to keep them
  linked by a button on the card («длина = глубина основного»), so the schema does not move twice.
  Confirm, or say that the line is the bore and a row of holes is a row of lines.

- The scope of the two buttons (U131). «Сверлить» and «Удалить сверловку» on the common panel: K3
  applies the drilling to the whole product («Сверловка изделия»), which would drill a line left from
  an experiment. The proposal is to act on the selection when there is one and on the whole open
  product when there is none, with the label saying which. Confirm.

- How a copy is made (U132). The owner names a copy mode; our tools make a copy by dragging with Alt
  held, and a mode is a second way to do one thing. The proposal keeps both: Alt-drag for the copy a
  maker makes while drawing, and the explicit copy cell for a maker who wants the mode. Confirm that
  the drag is not enough, or that the cell is not needed.
