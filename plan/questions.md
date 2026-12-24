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
- The prototype's four open decisions (ADR 0315, `docs/domain/prototypes.md` §11): where the
  workshop standards and the prototype library live (beside the workspace settings as versioned
  JSON, or behind a resource system); which formula surface a derived value may use (arithmetic and
  min/max only, or also conditions and table lookups, and whether any text entry is offered);
  whether a split's threshold belongs to the workshop standard, the prototype's own parameter or
  both, and whether its children are named left/right or 1..n; and whether a fit-out's minimum width
  may steer the split.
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

- Naming a K3 node as K3 names it (K20). The measurement is in `plan/notes/K20.md`: `ElemName` is the
  element tree written out in the shop's own stored order (post-order, a board as blank, its bands,
  then the part), and **no node states its position in that list** — `UnitPos`, `ParentPos` and
  `CommonPos` do not appear anywhere in the tree, in either the 7.4 original or the 7.6 re-save, and
  the chunk arrays named for them are sorted value sets, not columns. So the name cannot be derived
  from the file as it stands, and the size match that stands in for it is the reported defect (a side
  panel wears «Группа крепежа Саморез 4.0х16»). What unblocks it: the element table of this kitchen as
  K3 exports it — TElems rows with `UnitPos`, `ParentPos`, `CommonPos`, `ElemName`, `X/Y/Z` — or at
  least the rows around `UnitPos` 2212…2265 of one product. With those a session can say whether the
  list is in `UnitPos` order, and then look for the stored field that reproduces it (the header
  counter at `+14` and each part's prototype id are the two candidates left). Measured in a second
  pass (`plan/notes/K20.md` > *The block binding*): the list really is one block per product (20
  blocks in `3.k3`, paired with the scene's roots by board-count sequence), but a block's records
  carry no position code and no box past element 951, so a same-band part can only be bound by the
  record's order — 31 of 36 «Стойка» land right and 5 on code-12 boards. The unit header counter is
  per unit (162 distinct values on 162 boards) but does not order them as the list does, so it is
  ruled out. The `TElems` rows remain the fact that makes this exact.
- The local orientation (U152): how far the frame reaches into the document's rules. The object move's
  rule answers a world `MoveAxis` — the coordinate planes, virtual faces, the floor and the step — so
  either it learns to resolve along a rotated direction (a change in `model`), or the local frame
  governs the handles, the travel and the readout while the object move keeps its world axes. The
  owner's answer decides whether U152 is one gesture or a rule change as well.
- The local orientation (U152): confirm that the turn's rings follow the same switch, which amends
  ADR 0027's world-aligned rings, and that a multi-selection's local frame is the anchor node's own
  (the primary, as Blender's active object).
- The local orientation (U152): where the switch lives and how it is reached. A header cell beside the
  five mode cells has a width budget (the band already fills the narrowest window), and the free
  letters of the key table beside `Q`/`W`/`E` are few — name the key, or accept a menu row alone.
- The bottom bar (U153–U156): the cluster grows from navigation and display to the transform tools, the
  axis picker and the two step rows. The order of the work is the plan's (U153, then U154, then U155
  and U156); what is still open is whether the redesign goes before K26 in the order, since the
  integration session takes the head of `## Now`.
- The room's objects (U158, later): the owner puts walls, windows, doors and skirting in the tree's room
  group, and no class family describes them yet — the registry starts at furniture (`10` cabinets, `20`
  boards and trim). A room is a domain of its own: before one is drawn, decide whether it is a family
  of classes (`30`?), a document node of its own, or the maker's group named as a room.
- A Basis scene: does `File > Import` add a `.b3d` (or a `.fr3d`/`.f3d`) to the open document as a model does — one undo entry, the document keeps what was there — or open it as a new document and ask to save first? The import path is cheaper and stays undoable; the open path is what a maker holding a product file reaches for, and it would have to answer for the file's own materials and settings. The K3 question above is the same question, and one answer should cover both. Default: the import path, one undo entry.
- A Basis fragment's base point: no field proves one. `DatumMode` (1, 2 or 6 in the samples) and `LDistance` (`0` or `90`) are the only candidates, and neither value measures anything we could name. Confirm that the import keeps the document's own frame — the fragment's objects keep their numbers and the model is placed by its instances — rather than searching for a stored shift. Default: keep the numbers and report the frame as the file's own.
- A hardware document (`.f3d`) states its body twice: a constructive tree of profiles, revolutions and boolean steps, and a baked `TriData` mesh on each `FurnList` component. Which one does the import take? The tree is parametric and keeps the history; the mesh is exact and cheap and loses the parameters. Default: the tree when every leaf is a kind the import frames, the mesh otherwise, with the choice named per document.
- A bent panel (`Bent`, `BentContour`, `BentDirection`; 18 in one hardware document) has no flat equivalent in our document: import it as a mesh, refuse it with a sentence naming the object, or wait for the deferred bend? Default: refuse with the sentence until the bend exists.
- A revolution (`2002`) or a sweep (`2001`) has no feature in `model` — it carries `Extrude` and boolean steps only. Add a Revolve/Sweep feature (phase F) or bake those leaves to meshes on import? Default: bake to a mesh now and add the feature when a maker edits one.
- Is a Basis project file — the composition of an order and the paths to its products — in the import's scope? The program's own list of document types names no extension for it, so a reader would have to be told what to look for. Default: not imported; the order package is ours.
- The bottom bar's display popover now carries the two transform steps (U156) while the cell that opens it
  is still called «Настройки отображения» and the popover's first heading is «Отображение»: the two rows
  name themselves, so the surface keeps its name — or does it need a heading that covers both, and a new
  label on the sliders cell? The default taken: no heading of its own, because «Шаг» above «Шаг смещения»
  repeats the rows (the defect U155 recorded for «Заливка»), and the cell keeps its name until the owner
  says otherwise.

- A Basis `1004` step whose tool is a drill cylinder is a rule this build implements and no sample it
  measured holds: the twelve `.b3d` scenes carry no `1004` at all, and none of the steps in the
  documents subtracts a `3000`. The import reads the shape from `docs/domain/basis-file.md`, keeps the
  step's other operand and drops the step, because a drill cylinder is a line and never a body.
  Confirm that reading, or say what a difference over a cylinder should leave behind when a sample
  finally arrives. Default: the rule stands as it is (I4).

- A Basis `2001` sweep states a section and a trajectory and no station frame: is the section swept
  along the trajectory in its own plane, or in the plane perpendicular to the trajectory's tangent?
  The door fragments' frames read one way and the corpus proves neither, so the 8 sweeps awaited a
  decision before being baked (I5).

- A fitting whose body is a revolution needs `Feature::Revolve` in `model` (phase F) rather than a
  bake, because a maker has to edit that profile; the filed default baked it for a step's cutter and
  refused it as a body's first shape. Say which lands first (I5).

- A Basis mitre of the other chirality is imported as nothing: `EdgeBevel` keeps the outline on face B
  and sets face A back, which is the reference face N12 chose, and the corpus's end mitres are its
  mirror. A signed angle or a second reference face is a decision that carries an ADR and moves the
  bevel's core, its mesh and the order package; until it lands a mirrored mitre is counted and named
  in the log. Default: the count stands and the bevel keeps one face (I6).

- Whether a cutout may leave the panel's outline: two panels of `НКЛ.b3d` carry a channel whose band
  crosses a notch in the ring, and the cutout's core rule refuses a band that is not wholly inside
  the material. Clipping the band to the core cuts the right material but stores a shape the file
  never stated, while taking the ring as the outline loses the machining. Default: the cut is counted
  and the panel keeps its ring (I6).
- A fastener type's **details** — a connector's screw and nut, a rod and a dowel — are prose in `docs/domain/fasteners.md` §1 and not catalogue records, so a joint cannot choose per detail and the order package writes one row per joint where the domain asks for one per part. Does the catalogue gain details (a kind's parts with a series and a shift) before the application carries the choice, or does the joint keep to its type until a workshop needs a variation? K13 filed it as debt (`plan/debt.md`, `[panel]`) with the default of waiting for the catalogue.
- Basis-Mebelshchik panel `TexDir`/`TexAngle` (U185): the corpus states `TexDir` 1 or 2 and `TexAngle` radians, and U185 reads 1 as along the panel's length, 2 as along its width and a non-zero angle as anticlockwise from the length (normalising 0° to along length and 90° to along width). Confirm that axis reading, or name a sample that states the opposite — it is one small function in `crates/import/src/basis/scene.rs`.

- Panel end profiles, shift and the bottom radius (X176): for a new `EdgeProfile`, should the UI derive `shift` from the entered radii (only bottom -> face B, only top -> face A, both -> expose Shift), with validation rejecting or normalizing inconsistent combinations (A, recommended; no schema change); expose Shift always and let the user choose with model validation only (B); or reinterpret `bottom_radius` as always face B regardless of shift (C, changes existing K3/ADR 0311-0312 semantics and needs an ADR/migration decision)?
- Groove and milling tool storage: keep the current park model where `Groove` stores no tool and the card shows the park answer and suitable tools (A, recommended now; U260); store an explicit `cutter: Option<ItemId>` in `Groove`/`Panel` with a schema bump and ADR (B); or store a preferred tool in workshop settings/profile outside the document (C)?
- Edge banding flags and section types: add no model fields in this wave and rely on the picker plus explicit material per row (A, recommended; U258); add front/back, cuttable or T/P-profile references to `EdgeBanding`/`BandingSpec` with a schema bump and ADR (B); or put front/back defaults in the workshop profile rather than the document (C)?
- Shared ItemPicker boundary (U256): extract `crates/ui/src/item_picker.rs` as the one configurable popup host and make `MaterialPicker` a BoardView configuration (A, recommended; ADR if the shared module changes the UI host contract); parameterize `MaterialPicker` in place without a new module (B); or keep separate specialized pickers per kind (C)?
- Cutout end profiles (X177): implement `ProfileTarget::Cutout` geometry in `param` and `mesh` in this wave (A); temporarily refuse saving a cutout profile with a readable message and record the gap in plan/debt, then implement it in a later task (B, recommended as immediate protection unless capacity allows A); or keep saving it and show an error only in the card/Diagnostics (C, current behaviour leaves an unbuildable panel, not recommended)?
- Arbitrary face/contour milling beyond the external contour: keep the current outer-contour milling and say so clearly in the card, with arbitrary contours left to a separate task/ADR (A, recommended now); add a `path`/`ProfileTarget` to `Milling` with a schema bump and ADR plus kernel/param work (B); or reuse `CutoutShape::Contour` only for cutouts, not milling (C)?
- Open-frame context menu: Create fitting and Add accessory (U262): right-clicking a container currently offers Create fitting, which arms the filtered fitting insertion card, but the owner asked what it means and how it should work on an open frame/group. Keep it only where a container is genuinely the target with a clearer label (A, recommended if it stays), remove it from the context menu and leave fittings to the card/palette (B), or fold it into Add accessory together with hardware/fittings (C, requires deciding what counts as an accessory); also confirm what Add accessory should open — the existing interior/catalogue asset insertion path or a new accessory entity.
- Mesh export scope and glTF materials: should the UI export the whole scene by default, the current selection when one exists, or offer an explicit Scene/Selection choice (with the CLI exporting the scene unless a scope flag is given)? Should GLB carry only node names/basic PBR colours from the render library (recommended for a clean exchange file) or try to embed material textures; and should overwriting an existing file require an explicit flag/confirmation? (K32/K33.)
