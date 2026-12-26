removing 330 333
# Known debt

Gaps accepted for now. Read the entries whose tag matches the area of the task in hand; the whole file
is not part of a session start. An entry leaves this file when the fix lands.

Tags: `[view-state]` session versus document, `[render]` lighting and drawing, `[mesh]` geometry
editing, `[object]` constructive objects, `[panel]` panels and banding, `[scene]` tree and files,
`[gizmo]` manipulation, `[types]` properties and furniture types, `[engine]` commands and history,
`[perf]` frame and picking cost, `[assistant]`, `[ui]` panels, toolbars and icon artwork, `[design]`
module size, layer arrows and duplicated knowledge, `[plan]` the plan tool and its format,
`[catalog]` nomenclature, catalogues and supplier systems, `[import]` the Basis and K3 readers,
`[vendor]`.

- `[engine]` `fasten_fit` measures the fastener rows a panel authors and not the document's joints: a joint's bore wall and its reach through the stack are the same numbers of the same rule table, but the finding still reads `Panel::machining` only, so a two-sided joint that a workshop's table would refuse reports nothing. What lands it: the measurement over a joint's host and the panel the joint names instead of the neighbour `panel_behind` guesses, which is now recorded rather than deduced (K13, `docs/domain/fasteners.md` §4).
- `[engine]` A plug over a covered face is not derived: `docs/domain/fasteners.md` §3 S3 asks for the plug's presence to follow the face's exposure, and the document has no exposure test — the map's `Project::covers_face`/`Project::covered` names were cut from `plan/map.md` because no such method ever existed. What lands it: a query that answers whether another part's body touches a panel's face over a stretch, which the niche probe's `surfaces_meeting` and the move rule's `SurfaceBox` already half answer, and then `Code::ConnectionPlug` beside the two findings K13 landed (K13).
- `[panel]` A fastener type's **details** are not records yet: `docs/domain/fasteners.md` §1 defines a detail as a part of a type (a connector's screw and nut, a rod and a dowel), and no catalogue record carries one, so a joint names its type and its rule and no per-detail choice, and the order package writes one row per joint where the domain asks for one row per part of the joint. What lands it: the detail as kind data of a type, its series and its shift, and then the connection's per-detail choice — a catalogue task before an application one (K13, O35).
- `[scene]` A scene's factory numbers are one number and a build's default: `overlay_lap` is
  fourteen millimetres in `DEFAULT_OVERLAY_LAP` (`crates/project/src/lib.rs`) and a file written
  before the `settings` section existed answers it, so a scene built on the default does not say
  which number it was built with. O2 landed the home — `standards.json`, `model::Standards` — but
  the flip did not: a new scene still takes `SceneSettings::default()`, because the number crosses
  the `project` layer and the shell's new-scene path rather than the session's profile. What lands
  it: `Standards` gains the lap, `Document::new` takes the `SceneSettings` to start from, and an
  existing file keeps the number it carries, so this constant becomes only the reader's last resort
  (U124, O2, ADR 0240, ADR 0259).

- `[engine]` A front laid over the frame cannot be turned into one inside the opening yet. The two
  are told apart by the placement along the depth and by the trims, so the operation the owner
  described — "поменять на вкладной" — would move the board one thickness in, rewrite its four ends
  and, once hinges exist, their model; no command does it and no cell offers it. A maker deletes the
  front and lays it again (U124, ADR 0240).

- `[assistant]` `openssl-sys` is the one counted exception to the C-vendoring rule: the assistant's
  transport is `ureq` over the operating system's own TLS, and on Linux that is the system OpenSSL.
  `cargo xtask layers` allows the crate while the resolved graph leaves its `vendored` feature off and
  fails the moment a dependency turns it on, so what is forbidden is building OpenSSL from the C
  sources inside the crate, not binding the library the system already carries (J14, ADR 0189). It
  leaves when a maintained pure-Rust TLS provider exists whose crypto is neither `ring` nor
  `aws-lc-rs`; until then the vendored build is the breach, and the feature is the switch.

- `[assistant]` The assistant speaks one wire, the OpenAI-compatible one, and the gateway's other
  families are not implemented: `inference/anthropic/v1/messages` (content blocks,
  `tool_use`/`tool_result`) and whatever a Google family would be. Not building it was a decision,
  not an omission — measured 2026-11-23, every family path serves the same 105 (or 36, on the go tier)
  model ids, so a model reachable today is reachable on the OpenAI wire (J25, ADR 0235). It leaves
  when a model is served only on `/messages`; the price is a body shape of its own plus a family table
  derived from the model name, and a stub is the only way to prove it on a machine without a key.

- `[assistant]` A turn of the assistant panel advances one step per frame but asks for no frame of
  its own (`Chat::is_busy`, `App::serve_chat`), so a turn that is not stopped from outside still waits
  for the pointer between two calls: the channel was given its ring in X111, and the panel's own turn
  was not (X122, ADR 0225). Ask for the next frame while a turn is in flight, the way a landed call
  does.

- `[plan]` The first two lines of `plan/map.md` are `148` and `p` — the stray tail of a pipeline
  that wrote the file in an older session, left above the preamble. They are not part of any row and
  the gate does not read this file (X111).

- `[object]` A fit is the largest rectangle **through the pointer**, searched in the section's own chord
  polygon. A pointer standing in an arc's outward bulge is outside that polygon, so no rectangle of it
  contains the hand and the plan falls back to the largest rectangle of the shape, which puts the part
  somewhere else: on `/home/alx/skaf.z3l` 97 of 884 sampled points of the L were such (the arc's sliver,
  up to 274 mm deep). The shape mode is exact there; the fit needs the search to run on the ring's arcs
  rather than their chords (N35, ADR 0204).

- `[gizmo]` A frame that keeps a ring answers its section exactly, but the niche's **box**, its corner
  list and the void tool's wireframe are the box of the ring's *chords*, so a frame with a deep bulge —
  the owner's arc is 274 mm deep — reports a smaller void than it reserves and the overlay leaves the
  bulge out. The cell's own ring would say it; the corners are a plane-only enumeration today (N34,
  ADR 0203).

- `[gizmo]` The niche tool draws the cell's **box**, so in a cut-corner or drawn-ring frame its
  wireframe reaches into the space the frame does not reserve and the callout prints the bounds of the
  shape rather than the shape (N29, ADR 0201). Draw the cell's own prism ring when a maker needs the
  niche tool to read the space the fill does.

- `[design]` `app` is a binary root without a library, so a second binary cannot share the shell's
  rules: `z3l directory` is a mode of the one program, because a second `[[bin]]` would write the rule
  for where `nomenclature/` lives (`settings_store::config_dir`) a second time. Split `app` into
  `lib.rs` plus thin binaries when a second window needs the shell, and move the directory window out
  of `app/src/directory_app.rs` then (ADR 0158).

- `[gizmo]` A turn is bounded by the bodies around the selection and not by the workspace's floor, so a
  ring swung far enough carries a piece below Z = 0 where a carry would have been held: the rotate rule
  reads no `MoveSettings` and no floor (X88, ADR 0177). Give the turn the same bound when a maker turns
  a piece through the bench.

- `[gizmo]` A turn has no typed angle: the shared scrub field belongs to a translate drag, and a ring
  drag answers the pointer alone (X88, ADR 0092). Add the field to the rotate gesture when a maker asks
  to turn by a number.

- `[gizmo]` A measured turn answers the *destination*, not the path (ADR 0166 read for a ring: the last
  angle the rule grants is always a free placement, but a hand that drags more than half a revolution can
  be granted an angle that swung the body through a neighbour on the way). Bisect the blocked interval
  instead of the whole angle when a maker turns a door right round.

- `[view-state]` The fill trims a hidden body by the box around it in the open product's frame, so a
  turned hidden part cuts a little more than it must (X73, ADR 0175). Trim by the body's own faces
  when a maker reports a shelf that is shorter than the void behind a leaned hidden wall.

- `[view-state]` The fill trims a hidden body on the board's own two axes only, so a hidden board
  lying across the board's thickness at the same height cuts the footprint instead of moving the
  free axis (X73, ADR 0175). `TooSmall` is the honest answer today; a fill that steps over a hidden
  slab is a tool of its own.

- `[view-state]` Selection and open containers still live in `ui::Editor` and the view camera in the
  shell, although ADR 0029 places them in the session. Cameras and lights are document nodes with
  viewport icons.
- `[render]` The frame uses the first authored sun light plus up to eight point lights; a ninth and
  later point light is stored but does not shade the viewport, and there is no culling by importance
  or distance. Point brightness uses a fixed shader exposure rather than a scene exposure, so a close
  or very powerful lamp clips its highlights; there is no tone mapper. Only the key light casts
  (ADR 0143): a point light lights through a panel, and one map of 2048² serves the whole scene, so
  two cabinets a workshop apart share the same texels.
- `[render]` An authored camera uses the scene default near and far planes because the model does not
  store them.
- `[object]` A constructive object supports one `Extrude` feature; there are no booleans, fillets or
  other feature kinds yet. Collapse is a one-way door and only undo brings the history back. The
  object card still offers `X, Y` text lines for a line-only ring beside the viewport editor.
- `[object]` A contour's self-intersection test samples each segment into chords; a crossing finer than
  0.1 mm inside an arc can slip through. An exact segment-pair test can replace it when the sketch
  editor needs the last tenth of a millimetre.
- `[object]` An arc stores a rounded centre, radius and angle rather than its two endpoints, so a
  joint at an arc is judged with a radius-dependent slack (ADR 0072). Storing explicit endpoints at
  schema 20 would make the arc end exactly the point the user drew, return the tolerance to one
  micrometre for every pair, and drop the pair rule from `to_geometry` and `joint_tolerance_mm`.
- `[object]` Along-contour movement at a corner shared by two arcs is refused with `ArcJointMismatch`
  when no point sits on both circles at millidegree resolution, because neither stored circle may be
  bent. Free movement rebuilds both arcs and is the default, so the grip only needs to avoid that
  motion at such a corner.
- `[mesh]` Vertex markers and face fills are painted over the viewport image without an occlusion test,
  so a vertex on the far side of the mesh is visible and selectable through it. A depth readback or a
  pick pass can hide the back vertices when the first large mesh makes it matter.
- `[mesh]` Mesh editing selects and moves vertices and whole faces; there is no edge selection and no
  face extrusion yet.
- `[perf]` Vertex picking and marker painting walk every vertex of the edited mesh each frame; a large
  mesh needs a spatial index or a GPU id pass. Face picking walks every polygon and its fan triangles
  each click.
- `[perf]` The gizmo preview rebuilds every drawable's world vertices on each pointer move. Camera and
  light drags already skip the upload, but a geometry drag still does not. An incremental transform
  buffer per drawable can replace the full upload when a large cabinet makes it visible. A vertex drag
  also re-tessellates the edited mesh on every pointer move instead of moving only the affected
  triangle vertices.
- `[perf]` The selection highlight re-uploads every mesh when the selection changes; an incremental
  colour update or a GPU id pass can replace it.
- `[perf]` A drawable's world transform is still baked into its vertex and edge buffers, so a body
  that moves re-uploads its vertices even though its mesh is unchanged (X57 keys a buffer by the
  transform as well as the mesh). One buffer per unique mesh plus a per-drawable transform in a
  storage buffer or an instance attribute would turn a move into a small write; a uniform slot per
  drawable cannot hold a scene, because a uniform binding is capped at 64 KiB.
- `[engine]` History records one entry per command. A drag of a whole selection is one command, but a
  task made of several commands (a future assistant task, for example) cannot yet be grouped into one
  step.
- `[assistant]` Faber is designed (ADRs 0028–0032) but not implemented; the scene store now gives a
  background job a file to open, but there is no headless binary or query surface yet.
- `[scene]` Save and load exist in the shell. Gaps: the window's own close button does not ask about
  unsaved changes (only the menu's *Exit* does), and there is no autosave. `app` still starts from
  `sample_session()`; a new empty scene is one menu click away.
- `[scene]` *Open* and *Save as* ask the system file manager, and a pick that never comes back holds
  the pair: `rfd` waits on the portal's D-Bus call with no timeout, so a crashed
  `xdg-desktop-portal` leaves the picker busy until the window restarts, and the binding reports no
  refusal of its own — a portal that is not there answers `None`, the same as a cancelled pick, so
  the status bar cannot say why nothing happened. The dialog is also not owned by our window, because
  no parent handle is passed: on Windows and Wayland the file manager is a window of its own rather
  than a sheet of the editor's (ADR 0182, X91).
- `[scene]` A scene written by an earlier build is not migrated to the current frame: there are no
  releases and no user files yet (`plan/rename.md`), so an old pre-release document may load with a
  different world shape instead of being converted. Owner's decision, 2026-11-10; revisit when a
  format ships to a user.
- `[types]` Parametric cabinets do not exist yet: M6 provides classification and properties, and
  product prototypes arrive later as user scripts over those properties.
- `[types]` A component has no separate "dissolve" operation yet: `node.component.convert_to_group`
  clears its marker, prototype keys and furniture type and then flattens it into the parent. There is
  no way to keep the component and detach its prototype record on its own.
- `[types]` The property catalogue is not designed: user properties are free-form and the inspector has
  no type editor for `Structured` values yet.
- `[types]` Furniture types have no registry-backed picker: the inspector edits the raw `GG.TT.VV` code
  and the scene tree shows the stored code, while names and ancestry live in
  `docs/domain/furntypes.md`.
- `[types]` Queries exist in the model and the scene tree selects a furniture-type subtree, but there
  is no engine command or saved report over a query yet.
- `[gizmo]` The rotate rings do not snap: an angle is the pointer's own. A translate drag snaps to
  the coordinate planes, the frames and the part faces inside the workspace's tolerance (ADR 0146);
  no angle has a step the maker can set.
- `[gizmo]` The rotate rings are world-aligned only; a local-axis mode is not implemented.
- `[gizmo]` A panel's furniture drag runs along the world axis its thickness points most nearly at,
  not along its exact normal, because every surface the rule measures is a world box (ADR 0102); a
  board turned off the world axes therefore travels in one of the three directions. Measuring a
  board in its own frame is the larger change and nothing asks for it yet (ADR 0147, N22).
- `[gizmo]` The pivot is edited only in the inspector; there is no viewport pivot-pick tool yet.
- `[gizmo]` The orientation widget is hidden in a viewport smaller than 124 pt wide plus margins
  (148 pt), or 148 pt tall plus margins; there is no menu fallback for the six views or the roll
  ring yet.
- `[gizmo]` The screen-space overlays over the viewport that this entry still owns — the drawing
  draft, its preview and its phantom, the box tool's size label and its backing panel — carry fixed
  dark-theme colours, so on the light workspace the pale draft line and the near-white size label
  read weakly against the paper. They are `egui` paint, not frame ink, so they are the leftover of
  X8 (ADR 0087). The contour overlay is paid: its four inks are theme functions (ADR 0218), and the
  colour rule now reads the shell, with the modules that still owe an ink named one by one in
  `SHELL_INK_DEBT` in `xtask/src/ui_rules.rs` — `box_gizmo`, `document`, `draw_gizmo`,
  `extrude_gizmo`, `gizmo`, `gizmo_math`, `rotate_gizmo` and `scene_gizmo`, all under `app/src/`.
  Paying one takes its name out of that list, and the list cannot grow.
- `[gizmo]` An extrusion pull previews its new height as a wireframe prism, not a shaded solid. A
  solid preview needs the evaluation cache to accept a previewed height without a document write.
- `[panel]` The core outline at a line-arc or arc-arc joint still joins per-segment offsets with a
  straight connector; only the band strips are intersected analytically.
- `[panel]` Band trimming relies on 3D booleans; when truck finds no solid the earlier band is rebuilt
  untrimmed instead of failing the build.
- `[panel]` A legacy file can still carry a corner banding on a point corner; the card does not show it
  and it is removed when the corner next becomes a segment.
- `[panel]` Blind cutouts that overlap any other cutout or cross the core edge are still rejected until
  the 3D edge-pocket stage.
- `[panel]` A contour banding row names its ring segment by number only; the card cannot highlight the
  segment in the viewport, so the user has to count segments to band the one they mean.
- `[panel]` Command validation (`panel.resize`, `panel.edge_banding.set`) still uses stored fallbacks
  for some checks; rendering and diagnostics use the catalogue.
- `[panel]` The saw rules an order package declares — a 4 mm kerf and a 10 mm trim per side — are
  constants in `crates/export/src/manifest.rs`, not workshop data. A shop with another blade gets the
  default in its package until a workspace setting (or the catalogue) carries the rule; the contract
  block is already there, so only the source of the numbers changes.
- `[panel]` An edge-banding material has no stock block: a roll is bought by length and the package has
  no unit for a roll price, so its `materials` row writes zero in the four stock columns. A roll price
  needs its own unit and its own column, which is a later decision.
- `[panel]` Nothing in the editor shows or edits a material's stock block or price: the catalogue is a
  file the shell loads, and until a catalogue editor exists the workshop edits the JSON by hand.
- `[vendor]` `vendor/truck-shapeops` is updated by hand when `truck` moves; see `vendor/AGENTS.md`.
- `[ui]` The header is one fixed row: at the narrowest window (640 pt) in Russian the band, the four
  view switches and the gear leave `Файл` as the last left-hand control that fits, so *Save*, *Undo*
  and *Redo* and the whole tab row are clipped away (they keep their keys and the File menu). The
  band is always visible by the owner's decision (U115). A responsive header — hide the wordmark,
  then the tab row, then the dividers by measured width, and never a control that is the only way to
  an action — is its own task and needs the owner's shape.

- `[ui]` A widget inside an `egui::Area` is missing from the accessibility tree: the frame's
  `accesskit_update` carries the root ui's widgets only, so the tool card's ✓ and ✕ — and every other
  floating surface built as an area — carry no name a screen reader can read (found while aiming a
  test at the card's buttons, U115). Give those surfaces an accessible parent when `egui` exposes
  one, or draw the card in a layer the tree walks.

- `[ui]` The panel card is the last inspector surface that still stacks a header per group: thirteen
  of them on one panel node (name, dimensions, nominal size, resolved, material, shape, outline,
  bowed edges, bevels, banding, machining, diagnostics), every one open by default, so a 700 x 500
  shelf's card is longer than the panel itself. U93 gave the object card one reading order (ADR 0116)
  and left this surface alone; the same audit — what a node kind can use, what is derived, what is a
  mode — is owed to it.
- `[ui]` A creation tool lands at the scene root since X4; a node inside a container needs the
  explicit *Add child* arm of U31. Until then the only way is to create at the root and move the row
  in the tree.
- `[ui]` The regular polygon's `Sides` field has no refusal state: a value outside `3..=128` is
  clamped and a non-number falls back to six, while the field keeps the typed text. The tool builds
  a valid polygon instead of failing, but a typo is not named. A validated field can land with the
  polygon dialog, if one is ever added.
- `[ui]` A ring exposes corner grips only: the shape tag lives on `Path`, so a panel outline or a
  cutout ring has no circle, rectangle or polygon grips and no arc radius handle even when its
  segments are arcs. Ring-level shape metadata is needed before those handles can exist.
- `[ui]` The number field opens when a grip drag starts, not when a grip is merely hovered or
  clicked, so typing a value without moving the pointer first needs a tiny drag. A click-only path
  would need the field to survive a press that never becomes a drag.
- `[ui]` The pull arrow opens only when the ribbon's *Extrude* button creates the body: the same
  `object.path.extrude` from the command palette or an API, and `object.extrude.create` from a
  contour, leave the body without a pull. The shell reads the height from the command result, so
  another entry point needs the same signal before it can pull too.

- `[ui]` A frame's height is typed only after a click: its card's field cannot take the keyboard on
  its own, because the height is what the hand pulls and a focused field owns the number instead of
  the pointer (`Document::update_box`'s `text_edit_focused` guard), and Escape in the field drops the
  whole draft instead of giving the number back to the pointer. A frame whose height is typed before
  it is pulled needs the field to pin the pointer and Escape to release the number — the distance
  fields' rule (ADR 0103) — which is a key path, not a flag (N19).
- `[design]` `app/src/main.rs` `viewport` is one 635-line function. U45 moves it onto
  `Document` with the rest of the scene-bound state, so the S7 audit filed no split; it is measured
  again and split there.
- `[design]` `impl Z3LApp` is 1620 lines over 40 fields. U45 extracts about twenty fields into
  `Document` and the viewport and file state into `tabs.rs`, so the audit filed only the two moves U45
  does not perform (S21 Home, S22 the chrome) and the impl is re-measured after U45.
- `[design]` `ui/panel_card.rs` (989) and `ui/object_card.rs` (989) sit under B4's 1000-line ceiling
  and their impls under 800 (`PanelCard` 432, `ObjectCard` 469), so the audit filed no split although
  F6 named them.
- `[design]` Twenty modules carry 25 or more public items (B6). Each is one value family or one command
  family whose header states what holds it together (`geom` segments, `model/contour.rs`,
  `model/primitive.rs`, `engine/node_cmds.rs`, `model/panel/machining.rs`, `ui/theme.rs`); the audit
  filed only the two over B4's size ceiling (S9, S14).
- `[design]` The task report selects `plan/debt.md` and `plan/questions.md` entries by the task's
  `files:` paths, their crate directory, a file stem and the crate tag (`[engine]`); an entry that
  names the area in prose only is not selected, and `cargo xtask task --all` prints every entry.
  Keeping the tags and the `files:` hints honest is what makes the selection useful (P4).
- `[design]` `cargo xtask task set --field files` replaces a `files:` hint only when it sits on its own
  line, which is the layout `task add` writes; an inline hint on the marker line must be moved by
  hand first. Every entry in `plan/BACKLOG.md` already uses the line form (P6).
- `[design]` The gate cannot see a number. `plan/refactor.md` §2 says an entry's "N production lines"
  and the report's measurement must agree, and nothing compares them: S14 closed with 547 and 172
  against the 574 and 212 the report printed, and the arithmetic of the two sums was wrong for a
  week. `cargo xtask task <ID>` prints both, so a closing session can see the drift; a rule would have
  to parse prose (P10).
- `[design]` `plan/map.md` is checked in one direction only: a row must name a path that exists, but a
  new module needs no row, so a split that creates `geometry.rs` leaves the map silent and the gate
  green. A path-to-row rule would fire on every `mod.rs` (P10).
- `[design]` An open task may cite an ADR number it will write — U45 reserves 0081, a hole in the
  sequence — so the gate checks a citation only once the task closes. A reserved number can rot
  unnoticed until then, and the report prints `(no file in docs/decisions/)` (P10).
- `[design]` Nothing proves a plan edit came from the tool: the gate validates what the files say, not
  how they got there, so a consistent hand edit lands and `cargo xtask ci` stays green. `--repair`,
  `file` and the missing verbs closed every reason to type the plan by hand; the rule that a session
  does not stays a promise in `AGENTS.md` §6.1 (P10).
- `[perf]` A hidden branch is released from the evaluation cache like a deleted node, because
  `EvaluationCache::finish` drops every entry the pass did not touch. Hiding a large assembly and
  showing it again rebuilds every mesh in it; keeping the entries while the flag is set means the
  cache has to know the hidden set instead of only the revision (U48).
- `[ui]` The message table covers the captions, hints and menus of `crates/ui` and the shell, but the
  detail of an engine `CommandError` and of a drag refusal in `gizmo_math` still reaches the status
  bar as its English `thiserror` sentence. The `units` refusals are mapped (`length_error`,
  `degrees_error`); the engine and drag ones need the same mapping at the UI boundary, or the status
  bar says half a sentence in the other language (U49).
- `[ui]` A preset tints the chrome but not the viewport: `scene::SceneColors` still names exactly two
  frames, dark and light, whose clear colour, grid and line ink were chosen for the neutral palette,
  so P2 ink·azure and P4 slate·mint draw their scene on a neutral background and the tinted ribbon
  reads against it. Deriving the frame's ink from the active palette — a `SceneColors` per preset, or
  a clear colour mixed from the palette's surface — closes the seam (U71, ADR 0089).

- `[ui]` The view cluster centres on the whole scene rectangle, so in a window narrower than both
  expanded panels plus the cluster (about 760 pt; the minimum window is 640 pt) the panels draw over
  it and it disappears until one is folded. The corner widget had the same problem and U73 clears it
  there; the cluster waits for the same treatment.

· `[ui]` The inspector's widest rows — the name field beside its *Rename* button and the property rows — need about 355 pt, so a 226 pt floating panel draws them clipped or scrolled sideways (`side_panels::scroll_body`). The rows should reflow to the panel width (a wrapping label, a narrower field) so the horizontal scrollbar goes away; the panel keeps its rectangle either way (U73).

- `[engine]` Holes, grooves, cup bores and mounting patterns have no machining kind yet, so
  `Operation::Holes`, `Grooves`, `CupBore` and `MountPattern` have no command to refuse. The hardware
  commands must read `NodeRules::admits` when they land, as T4 did for contour, edge banding and
  cutouts.
- `[mesh]` A panel's derived holes are computed and cached but never drawn: the viewport paints the
  undrilled body, so a cup bore is invisible until a task decides how a bore is painted — a decal, a
  marker, or a real boolean per hole, which costs one kernel step for each of a door's dozen holes.
  The record says what is wrong and never guesses the fix.
- `[panel]` The material a drilled hole is clipped against is the core minus its through cutouts,
  across the full thickness. A blind cutout that thins the board where the bore lands and an end
  bevel that shortens the material beside it are not read yet, so both answer a hole that the shop
  would have to correct; the crossing needs a material that varies with the point, or two
  diagnostics that name the cutout and the bevel (O10).
- `[ui]` The panel card's size fields, banding menu, shape section and machining add menu name the
  class's reason when it forbids them, but the class picker still offers every row: a person can
  choose a class whose host the assignment then refuses and reads the engine's English sentence in
  the status bar. The picker should filter its rows by `host`, the way it already filters a query
  (T3, T4).
- `[gizmo]` The empty-space tool refuses a post in a splayed niche, although a post spans the depth as a
  rectangle: the free x-range it may stand in is the intersection of the section's width over the whole
  depth, which the trapezoid's two wall lines answer exactly, and the model could hand that range to
  the post. Until then a maker fills a splayed niche with shelves only (N7).
- `[gizmo]` A shaped niche's walls are checked for height at the void's floor and ceiling, not along
  the whole span: two boards that meet in the middle with the envelope behind them would pass as one
  wall. The union of the coplanar faces' extents would close it; the samples are one micrometre apart
  and no furniture case this tree builds has such a gap (N7).
- `[gizmo]` A niche bounded by a curved surface — a bent panel, a rounded body, a cylinder — is
  measured by the box around that body: the cell is conservative, so a part fits with a gap and never
  cuts in, but it does not follow the curve. An exact curved section needs a surface query that can
  meet a curved face and a section that can hold arcs; the cell, the fill and the bevel are planes
  only (N9, N12).
- `[gizmo]` The corner brackets of an open level draw from the bounds the last evaluation measured,
  so while a part inside the open group is dragged the bracket stays on the committed box and snaps
  when the move commits. Feeding the previewed placements into `LevelBounds` would make the guide
  follow the ghost the way the frame does (U89).

- `[engine]` `panel.contour.create` is registered, labelled and parameterised, and no surface runs it:
  the free-outline cell of U90 builds a `panel.create` with an outline, so the command duplicates a
  path that exists. It is declared `Api` in `crates/ui/src/inventory.rs` today; either a surface takes
  it or the command goes, and deleting it is the smaller change (U94).

- `[engine]` `panel.fill` is the one command over the niche measurement, and no surface runs it: the
  three fill cells stay the empty-space gesture, which paints a ghost through the parts the person has
  switched off (`Sight`, ADR 0175) and writes that ghost through `panel.create`. The command measures
  every part in the way, because a caller has no sight to hand in, so routing the gesture through it
  would make the click create a part the ghost did not show when a hidden part is inside the void. One
  path for both needs the hidden set in the command's parameters, which is view state in a write
  (ADR 0226); a caller that wants the command's answer asks `query niche` first (N37).

- `[engine]` `object.cuboid.create` names the box by the word the ribbon prints, and no surface runs
  it: the box cell is the rectangle gesture (ADR 0138), so the cell cannot dispatch three typed
  sides, and the palette has no field to ask for them. The command line and the assistant are its
  doors, which is the caller the cell could not serve; a ribbon face that types the three sides
  would be a dialog the ribbon does not have yet (X105).

- `[ui]` A key is data (`KEYS` in `crates/ui/src/inventory.rs`) but a *person* cannot yet reassign
  one: the table is a const, so the Settings page reads the defaults and draws no field. Remapping
  needs the table to become a value the workspace settings carry — a per-id override merged over the
  defaults, one write per edit and a "Restore defaults" button — with the same tests this task added
  walking the merged table rather than the const. It waits for the owner's word and for a Settings
  section that can hold it (U96).

- `[gizmo]` A sketch tool hands the snap resolver no face, so the `face` kind never captures for a
  drawing point: the point lands at the footprint of the corner or the edge the pointer names, and
  the ruler's own surface reading (which steps past a product's reserved box) is not shared with it
  (V5, U116). The atom already ranks a face the tool measured; the missing piece is one probe the
  drawing tools would have to ask before they hand it in. Add it when the owner asks to draw on the
  face under the pointer rather than on the work plane.

- `[gizmo]` The fill and the niche ghost keep the niche atom's cursor rule (`ui::pointer_point`) and
  do not read the snap resolver: the point they name is the *space* the pointer is in, so a snap that
  moved it by the tolerance would name the same cell and change nothing on screen (U116, ADR 0199).
  Revisit if a fill ever needs the pointer's *place* along its free axis as a snapped coordinate.

- `[perf]` Measured on 2026-11-17 in a headless run (`app/src/scene_build.rs`, the probe
  `an_edit_costs_the_walk_of_the_tree_and_not_the_vertices`, dev profile with opt-level 2): an edit
  anywhere costs 0.42 / 3.6 / 18.4 ms at 500 / 2 000 / 5 000 root spheres of 32 x 16, which is the
  same as a rebuild that changes nothing (0.41 / 3.67 / 18.4 ms) — the walk of the tree at about
  3.7 µs per node, now that a drawable's world box comes from the local box the mesh cache measured
  (X56; the same edit cost 27 / 109 / 285 ms while the walk transformed every vertex twice).
  A frame that changes nothing still costs 1.7 / 4.2 / 9.5 ms in the window, and that cost is the
  chrome (the scene tree draws a row per node), not the geometry. Cold evaluation is 0.58 / 2.2 /
  5.5 s, dominated by meshing (1.1 ms per 32 x 16 sphere). A click rejects an object by the box its
  mesh cache measured and casts only what the ray reaches since X59, which re-measured this entry
  (the probe `a_click_costs_the_objects_and_not_their_triangles`, best of five): 0.06 / 0.25 /
  0.62 ms over empty space and 0.14 / 0.35 / 0.79 ms through the field at 500 / 2 000 / 5 000
  objects, against 16 / 64 / 161 ms while the cast walked every triangle of the frame. The
  remaining cheap fix in this area: let the mesher write one flat index list while it builds
  instead of filling `model::Mesh`'s `Vec<Vec<u32>>` and flattening it afterwards. A picking BVH is
  the larger step a measurement no longer asks for, and the world box of a turned round body is the
  box of its box, filed as X62.
- `[perf]` The upload follows the same rule since X57 (`app/src/scene_build.rs`, the probe
  `an_edit_uploads_one_drawable_and_not_the_scene`, real adapter, 1280 x 800 target, best of five):
  at 500 / 2 000 spheres one edit costs 0.26 / 0.92 ms and an unchanged frame 0.17 / 0.89 ms, while
  the whole edited frame into an empty renderer is 102 / 371 ms, which is what every edit cost
  before. The frame-wide edge list with its 4 M line-vertex budget went with it: each drawable owns
  its lines, so the 5 000-sphere stress scene draws every ball's wireframe, and a single drawable
  past one buffer is a readable refusal instead of a cut (X60).
- `[render]` The outline ink is one black constant for both variants since U108, and the edge buffer
  is one of the values a line buffer is built from: a strength drag (X64) and any change of the ink
  re-upload every edge buffer, once per change rather than per frame at rest. Two consequences wait
  for a line uniform: a strength drag costs the X57 upload of the whole frame (0.9 ms at 2 000
  spheres, ~370 ms in the 5 000-sphere stress scene), and the *wireframe* and *shaded with hidden
  edges* styles draw black lines on the dark background, so they read faintly
  (`target/ui-shots/wireframe-ink.png`). Both go away with the same change: a line ink and alpha in
  the per-pass uniform (a third dynamic offset beside the camera and ground slots), so a style and a
  strength become draw-time values instead of buffer keys.
- `[render]` The floor plate writes no depth (U108), so a body under an opaque floor is hidden by the
  plate's blend while its form outlines still draw: at 100 % opacity an underground part reads as a
  wireframe ghost instead of nothing (`target/ui-shots/floor-opacity-100.png`, U109). Either the
  plate writes depth when it is opaque — which gives up the U108 pass-through the see-through floor
  replaced — or the edge pass learns the plate as a second occluder, which wants the plate's depth in
  a buffer a line can test against.

- `[object]` `object.collapse` builds a body through the analytic backend, which answers exactly one
  extrusion; a body with a boolean step, or an outline with a hole, is refused with
  `UnsupportedConstructive` (the hole names the kernel in its own sentence, G5), so a maker who
  wants the cut baked as a mesh cannot have it until the command path can reach the geometry kernel.
  The command signature carries the project, the directory, the params and the contact adapter, and
  an evaluation service beside the contact one is the seam that closes it: one factory installed by
  the shell, one ADR, and the same seam serves the CLI, which has no kernel today either (W1,
  ADR 0197).

- `[object]` A contour edit on a body whose outline carries a hole rewrites the outer ring and leaves
  the holes where they were (`Constructive::set_path`), so a ring pulled smaller than the opening
  leaves a hole outside the material: the profile's area turns negative and the kernel answers with
  nothing rather than a sentence. Either the edit moves the holes with the ring it shrinks — a hole
  that stops fitting is dropped or scaled with it — or the command refuses the edit while a hole
  would fall outside, naming the ring (G5).

- `[ui]` The object card's measure line names the segments of a body's outer ring and says nothing
  about the holes the outline carries, so a frame pulled out of a drawing reads as an ordinary ring
  (G5). The line wants one more part — the hole count, beside the segment count — with its message
  in both languages.

- `[plan]` `cargo xtask task note` lifts the body's first line into the heading `# <ID> — …` and
  keeps that line in the body, so a note that names its subject in its first line shows the sentence
  twice. Strip the first line from the body before it is written when it is the heading (X95).

- `[render]` A window's pane follows its light on commit, not during the drag: the frame is rebuilt
  when the document revision changes and a gizmo drag writes nothing, so the lighting follows the
  pointer through the uniform while the pane stands where the last upload put it. The fix is the one
  the drawables already use — a previewed placement in the frame the shell renders — which needs the
  evaluated frame copied with the panes moved rather than rebuilt (L2).

- `[render]` A tinted pane seen through glass reads above the hand-summed series of its internal
  reflections: 3, 8 and 21 percent in red, green and blue for a 400 mm slab at 40 degrees, while the
  clear pane is exact and a matched-index slab reproduces Beer-Lambert to five decimals. The
  discrepancy grows with the tint, so it points at a further internal path or a path length the series
  does not model rather than at the absorption law (Y2, `plan/notes/Y2.md`).

- `[scene]` The authored camera of `crates/project/tests/golden/scene.z3l` sits at the origin looking
  along `-Z` while the model it is meant to see stands in `+Z`, so a render from the scene's own camera
  is black and `z3l render` needs `--camera fit`. The fixture's camera is the defect, not the render:
  the golden file is regenerated by `crates/project/tests/make_golden.rs` when the schema changes, and
  its camera placement belongs to that generator.

- `[plan]` A field label is found wherever a word starts, not only where a line starts, because a lead line
  closes with `— rules: B1`. The cost is that a body whose sentence carries a label word is read as two
  fields: P19 said `… to run its four commits: plan/rename.md …` and the half after the colon became a
  `Commits` field, which a later `task set --field Done` rewrote on its own line (P21 measured this). A
  re-wrap by the writer can produce the same split by landing a label word on a line break, so the entry
  format and the parser do not agree about what a label is.

- `[mesh]` The arrangement welds at a nanometre (`VERTEX_TOLERANCE = 1e-6` mm) while the document's
  joint rule allows tens of micrometres (ADR 0072), and `Contour::to_geometry` now closes the
  difference for every stored ring. A caller that hands `geom::union_regions` a ring built directly
  in the geometry layer with a joint gap is still outside the contract, and what it gets is not even
  a consistent refusal: a single gap is bridged when the neighbouring edge's supporting line crosses
  the arc's circle (measured on X103: a 600 mm sector with a 10 µm gap unions correctly), and a ring
  with a gap at each side of its arc loses every piece, which is how the owner's `cross.z3l` answered
  "the rings do not meet". The boolean should refuse an open operand with a sentence instead of
  repairing one gap and dropping the rest.

- `[assistant]` The inspector's `shelf_fit` has no bearing check: ADR 0191's "bearing under 30 mm"
  is a fact about the shelf's support — a pin, a cleat, a groove — and the document has no hardware
  entity to measure it against. The width fit and the loose warning ship now; the clause joins the
  set when the hardware catalogue does (J9, M8).

- `[assistant]` `sheet_fit` allows both quarter turns of a part because grain is not document data
  (ADR 0216): a material's grain arrives with the decor the shell decides, not with the panel. The
  day grain is stored the rule reads it and drops the turn the grain forbids (J9).

- `[assistant]` A front's mounting form — overlay, inset or half-overlay — is carried by the hinge
  class and not by the door, so `door_gap` reads the opening as the product's width and a pair's
  outer edges as flush. An inset front in a case can draw a false warning until the form is document
  data (`plan/questions.md`, J9).

- `[assistant]` The assistant panel lists six findings and an "and N more" line; a row selects no
  node and a suggested fix is not a button. The tool answer carries every finding and every command,
  so the model can act on the list a person cannot yet click (J9).

- `[engine]` A piece cannot be put into a frame it is not a child of. Measured by the acceptance test
  (J13, scenario 5): `product.placement.set` on a product whose box would land inside another
  product's envelope is refused — "`Распашной шкаф 800×460×2200` would come to rest inside `Ниша`" —
  and nothing reparents an authored piece: `product.create` takes the root or a plain group as its
  parent, `node.group` makes a group out of siblings and `node.ungroup` the reverse. The owner's
  sentence "поставь его в нишу 820 × 2140 × 580" therefore ends in a refusal, and the 60 mm by which
  the piece is taller than the niche is arithmetic the model does, because no rule measures a piece
  against a frame it is not part of. What would land it: a `node.reparent` command with the write
  guard's containment rule unchanged, or a "put this piece in that frame" operation that also records
  the intent, and either one is the owner's decision.

- `[assistant]` The panel's model cannot see the scene. The tool server draws a picture
  (`render_preview`, ADR 0228) and a process that owns the loop may ask for it over the channel, but
  the chat wire offers no such tool: its answer would have to travel on the OpenAI wire as an image,
  which the port does not carry (J29 lists `command_list`, `query` and `inspect` and stops there).
  A model in the panel therefore proves a closed cabinet, a door gap or a mirror by `query parts`,
  `query bounds` and `inspect`, and never by looking. It leaves when the wire carries one picture and
  the port answers it — the `Previewer` the shell already holds is half of that.

- `[assistant]` A call an agent process makes lands in the scene in front, not in the tab that started
  it. Each tab owns its chat and its own backend (`Document::chat`, ADR 0233), but a process reaches the
  document through the window's one channel — `z3l mcp bridge` presents `channel.json`'s token and
  copies the process's tool calls to the socket — and `Call` names no tab, so `App::answer_channel`
  answers `self.tabs.active_mut()`. A turn in a scene behind therefore cannot pause its process, and a
  batch that process lands edits the front document; the endpoint kind pauses honestly, because its
  whole turn is driven by `serve_chat`. What would land it: the bridge carries the tab it was spawned
  for, `Call` gains that field, and the window answers that tab instead of the active one — or one
  channel per tab, which costs a socket and a token file each. Either is a change to the tool server's
  contract for every client, so it needs its own task and record (J24).

- `[ui]` The Panel cell's second method, «Rectangle» — a plain board drawn on the work plane and then
  sized in the card — is in the map and planned (`run: None`): cutting it needs a drawing intent that
  turns the drawn ring into a `Rect` outline so the card can still edit the sides, and U123 shipped
  without it. The cell draws one live method and no caret until that intent lands (U123, ADR 0239).
· `[ui]` The evenly fill's plate reads its two distances through a `Distances` that holds one
  part's extent, so while the *far* gap is pinned the near field can show one frame of the number
  the previous row left: a typed far distance (U125) lands with the neighbours re-divided on the next
  frame, and the near field follows. Nothing is written wrongly and the settled frame is right, so
  the fix is a row that owns its two ends instead of borrowing a part's; it waits for a second
  consumer of the row gesture. The count of a row is reached by clicking its field, not by Tab: the
  shared `Distances::tab` walks the two gaps only (U125).
· `[ui]` `Document::update_row` repeats the plate's tail of `Document::update_fill` — the choices, the
  pick, the re-plan — while the two share `gap_fields` and `apply_fill_pick`. A third fill gesture
  would make the tail an atom of its own; two is not yet a pattern (U125).

- `[types]` A workshop's catalogue still keeps its connected-package list in `directory.json`:
  O19 renamed the word everywhere the code says it, and this file was left because it is a
  workshop's own data on its disk rather than a name in our source. Renaming it is a format
  change the workshop has to make by hand, so it waits for the owner's word; until then the old
  word lives in `crates/catalog/src/source.rs` and `crates/catalog/src/write.rs` (`DIRECTORY_FILE`).

- `[plan]` `task step` and `task note` refuse in a stream checkout when the id comes after a flag: the
  ownership check reads `args.get(1)` before the options are parsed, so the documented `cargo xtask
  task step --now <text> --resume <text>` (AGENTS.md §6.1) is refused as "task --now belongs to the
  `app` stream" (`state-contract/src/cli/write.rs`, `own_task_refusal`). Writing the id first works,
  but nothing says the order matters, so a session reads the refusal as a rule and cannot keep its own
  note true. The fix is to parse the options and take `words.first()`, as `step` itself does (O21).

- `[engine]` A placement rule answers a cell and nothing more: `RuleTable::apply` is a query, and no command
  writes the hardware instances and the machining the answer causes, because the instance node (O13) and
  the designed operations (O14) are not in the program. The panel card shows neither the table that
  answered nor the positions it yields; both land with the instances, as one undo entry (ADR 0150,
  ADR 0260).

- `[panel]` A milling is a through pass, because a band that stops at a depth leaves material on both
  sides of it and the kernel cannot subtract a tool with a hole: measured on a 700 x 500 x 18 board
  with a 6 mm bit, the ring extrudes correctly and `TruckKernel::boolean(Difference, …)` answers
  `Internal("boolean: This shell is not oriented and closed")` (O12). So a rebate along the edge — a
  shaped cutter's pass at a depth — has no record: `Milling` keeps the cutter and the offset and no
  depth. It waits for one of two shapes: a ring tool in `kernel-truck` (`and(target, not(ring))` is
  where it fails), or a ribbon of hole-free tools cut between the two insets. The card and the order
  package carry the through pass only, and the cutting parameters stay in the park.

- `[ui]` `catalogue.detach` is reachable only through the API: `Place::Api` is its only place
  (`crates/ui/src/inventory.rs`), because a person can reach an instance only from an insertion
  gesture and that gesture is not in the program yet. The command itself is finished — the object
  keeps its name, place, pivot, properties and machining, the record's contents become the scene's
  nodes under this document's fresh ids, and one undo entry brings the link back — so only its place
  is missing: insertion arms a record, previews it and commits the node, and the same context offers
  the detach with the warning the owner asked for (O13, O14, ADR 0117, ADR 0149).

- `[panel]` A resolved hinge drills nothing: `PanelEval` and `derive_holes` take a panel's drillings
  (`crates/mesh/src/lib.rs`) and no caller builds one from a part document, because
  `Drilling::source` names the instance node and the part's own node has to travel beside it, and an
  object inside a part document becomes a drilling only when a class row says so. That row is the
  owner's decision (`docs/domain/classes.md`), and the wiring is the resolve handing its drillings
  to the panel evaluation beside the instance's placement (O13, O10, ADR 0149).

- `[ui]` An instance that cannot resolve says nothing: a missing item, a missing file, a hash that
  moved, a cycle, the depth and the budget all leave `InstanceState` (`crates/engine/src/parts.rs`)
  filled while the viewport draws the recorded box, with no sentence and no instance card — the six
  states are read by the frame and by nothing a person can see. What lands it: the card names the
  record the instance places, the state it resolved to and the act the state allows, the way a panel
  card names its own diagnostics (O13, ADR 0149).

- `[render]` An instance's own envelope is never drawn: the frame draws the record's contents and
  nothing for the instance itself, so an instance whose part document carries nothing drawable has
  no body of its own to see, pick or measure, although `inspect`, the order package and the tree
  count it as one object. No decision fixes the shape yet — the recorded box drawn as the instance's
  envelope, or bounds derived from the resolved contents — and the placeholder tone the frame
  already uses (`INSTANCE_PLACEHOLDER_COLOR`, `app/src/scene_build.rs`) is the only precedent (O13,
  ADR 0149).

- `[ui]` `object.mesh.create` declares `Place::Api` although a person reaches it from the File menu's
  *Import model…* row: the inventory's closed list of places (`crates/ui/src/inventory.rs`,
  ADR 0117) has no row for a shell file operation — *Open* and *Save as* are shell actions with no
  row either — so the import declares the API rather than a place the table does not have. The
  capability itself is reachable and finished: the row asks the system file manager for a model, the
  answer becomes one object per mesh in one undo entry, and the entry is one undo press. What lands
  it: a decision that adds the shell's file menu to `Place`, or an insertion gesture that offers a
  model the way O14 offers a catalogue record (H1, ADR 0264).

- `[mesh]` A baked body whose places pass `MAX_SNAP_PLACES` (twenty thousand, a constant in
  `crates/model/src/mesh.rs`) answers only the triangles whose winding faces the eye and keeps the box
  it was baked with beside them, so the box's eight corners still stand in the air around a curved or
  slanted body, and a supplier's file whose facets are wound inward — a flipped normal, which an STL
  may carry — answers nothing of its own material and only that box. The budget is not a workspace
  setting, because a settings row, its store and its reset are a task of their own, and
  `Project::snap_marks` expands a body inside the budget into one `SceneMark` per place on every ask,
  which a vertex drag pays per frame while the pointer path does not expand at all (U130, ADR 0265).

- `[ui]` A fastener row places its bores and draws its record's model (U134, U135), and three pieces
  are still missing. The card prints the record and the stretch but not the count and the pitch the
  rule answers, so a maker reads "2 x 37 mm" only in the viewport. The response bore is not pictured
  where a panel stands behind the end: the body is the picture and the hole inside the neighbour is
  hidden, waiting for the cut mesh the whole program still owes (`[mesh]`). And only a rectangular
  end is placed — a contour panel's segment (`EdgeRef::Ring`) places nothing — while a record without
  a rule, without a part, whose file changed or whose thickness the rule does not answer places
  nothing **silently**; the card should say which of the three it was. What lands it:
  `Pattern::positions` rendered as numbers beside the stretch, the cut mesh's holes, and one sentence
  per refusal on the row (O14, O17, K13).

- `[ui]` A panel's end is chosen from a list, not pointed at: K3's other way — «укажите торец» in the
  viewport, or the panel and then its end — is not in the program, so a fastener line costs an add
  and a remove where a gesture would be one entry with Escape over an unwritten line. The program
  has neither a panel's outline in world space nor an "end under the ray" query, so the atom comes
  first: the outline from the node's world placement, the nearest end to the pointer, an arm in
  `Editor`, a highlight of that end under the hand and one `panel.machining.update` on the click
  (O14).

- [scene] A K3-Mebel project whose geometry is not in the file is refused, and rightly so, but the
  door is not explained: `110.k3` (7.4.2295, 1 436 886 B) holds chunks and recipes and no mesh
  record, and `1517.k3` (71 453 B) one 209-byte leaf and no pool — they are product documents whose
  geometry lives beside them, and `File › Import` makes a scene. Whether such a file is read as a
  catalogue (the `crates/catalog` door) or refused with a sentence that says it is not a scene is
  the owner's (K12).
- [scene] A 7.4 K3 project's boards whose unit states a position but whose blank is not a panel
  container stay containers rather than panels: `72.k3` has 22 of 159, and their geometry is drawn
  as the body the file's own block holds, so nothing is lost but the outline is not editable. Which
  of the two is the rule that build writes — a blank block, or a panel container this build did not
  read — is not measured (K12).
- [scene] A multi-product K3 project's parts overhang section 2's box: `72.k3` states
  1750 × 2800 × 2752 and its bodies run to 2865 wide and 3472 high (a panel and a profile that hang
  outside the room), so "the world box is the box section 2 states" holds for a one-product file and
  not for this one (K12).
- [scene] A K3 project's milling is counted and not carried: the `Frezerovka` chunk (30 records in
  `72.k3`) is the toolpath a board is cut with, and a panel has an outline and holes, not a pass;
  machining nodes (type 0 and 8) are counted the same way (`Skipped::machining`, `Skipped::milling`)
  (K12).
- `[scene]` A K3 board's blind machining is not carried: a ring on one cap alone is counted
  (`Skipped::bores`) and nothing is drilled, because our panel derives a hole from a `Drilling`
  object and the file's cup bore names no fastener this build writes. A through hole is carried as a
  cutout; a hinge cup, a groove and the milling profile wait for the drilling object (K9, K10, O10).
- `[scene]` A K3 board is named by the element whose final size matches it, and the cabinet sample's
  door matches two entries of that size (`фсГл` and `Фасад 'Глухой'`), so the import keeps the first —
  the file's own short word. The attribute list states sizes and no centres, so a size is the only
  key the reader has and two parts of one size are told apart by their order alone (K9).
- `[scene]` A mirrored K3 board is placed by the proper turn of its blank and not by its reflection:
  a placement cannot carry a mirror, and the outline is read from the blank's own caps. A board
  mirrored across one of its in-plane axes would therefore land with the wrong handedness while the
  bodies beside it bake the mirror into their vertices. No fixture draws one; the day one does, the
  ring must be reflected and re-wound the way a body's mesh already is (K9).
  of type 16, whose own layout this build does not read, so the import skips it and counts it
  (`Skipped::nodes`) — the products arrive without the shell they stood in. What lands it: read type
  16 and make its objects bodies, or give the document a room of its own, which it does not have
  (K14).
- `[scene]` A K3 *product* arrives as a group, not as our product: `1.k3`'s seven `Изделие` nodes state
  no class and no unit kind this build reads, so `product.create` is never called and the piece
  reserves no envelope even though its own box is right there. What lands it: a product predicate for
  a node whose children are boards and rails, with its raw box as the envelope (K14, K9).
- `[panel]` A K3 project states its banding width in its own banding-type string (`7230#260#9#16` — the
  16 is the band's width, which a shop cuts to the board), and `panel.edge_banding.set` takes the
  width from the catalogue record instead, so an imported band can report a catalogue width that
  differs from the file's. What lands it: an optional width on `PanelEdgeBandingSet`, and the import
  passing the string's width or the panel's thickness (K11).
- `[scene]` A K3 band has no catalogue record of its own: the file names its material and colour
  (`7230`, `260`), and `Settings.files.k3_banding` can map that number by hand but nothing reads or
  writes the table in the interface, so the import picks a band by the board's thickness instead. The
  owner's shape for closing it is a mapping table shown at import time — K3 material on the left, our
  record on the right — written from the same card, not only by hand. (K11)
- `[perf]` A mesh object's rebuild welds the same edges twice: `solid_geometry` runs `mesh_edges`
  and `mesh_all_edges` over the same triangles, quantising the same vertices to the micrometre and
  deduplicating the same edges through two hashed sets, one of which serves only the optional *all
  surface edges* style. Measured on the rebuild of `72.k3` (2026-12-10): 537 ms and 377 ms of the
  1.2 s, against 102 ms for `object_mesh` and 1.2 M faces. What lands it: the vertex key computed once
  per vertex, dedup by sorting instead of hashing, and the all-edges list derived only when that
  style is on; with a test that the two lists are unchanged for a cube, a sphere and a baked mesh
  (K18 filed it, `docs/performance.md` §4.1).
- `[ui]` The two steps are lifted by holding Alt, and nothing on screen says so while a drag runs: the
  Settings hints name it, and a maker at the model does not read Settings. A status-bar line for the
  length of the gesture — the step in force and the key that lifts it — would say it where the hand
  is, and would also show when Alt is already held (U151, ADR 0279).

- `[mesh]` A contour ring of exactly **two** segments that meet at both ends is refused as a
  crossing: `model::Contour::first_self_intersection` asks `shared_joint` for one shared joint per
  pair of segments, and a two-segment ring has two — its start and its end — so the closing one reads
  as a crossing. ADR 0221 says a half circle closed by its diameter is legal, so this is a defect of
  the model and not of a file; no measured Basis panel has a two-record ring (228 are four, 11 are
  one, the rest five to twelve), which is why the import is not blocked. Wants a fix in
  `crates/model/src/contour.rs` and a regression test beside it (I3).

- `[perf]` Two `crates/model` tests are wall-clock probes with a 16 and a 20 ms budget
  (`project::move_query::a_drag_in_a_hall_of_three_hundred_bodies_is_built_at_once_and_measured_where_it_reaches`,
  `project::snap::a_hundred_thousand_vertex_body_answers_a_corner_of_one_frame`), and under a loaded
  machine one of them failed a `cargo xtask ci` run that every later run passed: a gate that fails at
  random is worse than a slow one. Wants the probes to count work — bodies built, vertices walked — or
  a budget derived from the machine, as P32 did for the two probes it removed (I3).

- `[import]` A Basis document's `Edges` blobs are not read: 133 in the owner's corpus, and a
  third-party viewer frames one as a `u32` record count followed by five kinds of record. Nothing of
  this build needs them yet — a board's bands come from its own strip boxes — but a band's own
  grammar would give a cap's exact trim where the box gives its extent (I4).

- `[import]` A drilling pattern's plane basis is unproven: eight of 1 832 holes carry a `Contour`,
  two of them 24 circles, and the file states the circle's `(x, y)` with no basis for the plane it
  lies in. The two candidate readings disagree (`docs/domain/basis-file.md`), and a wrong one drills
  24 holes in the wrong place, so a pattern is counted and named and only the hole's own line lands;
  a maker who wants the 24 points of a slide imported has to name the basis (I4).

- `[import]` The 472 holes of a `.f3d` document's components wait for a task that ties a component's
  holes to its body: the body of a `.f3d` already imports, but the document holds no instance that
  would set the component's frame in the world, so the import counts them and names the file (I4).

- `[plan]` The primary's `task close` for a task of a declared stream says "the work order is
  empty" when it folds it: the message prints `next`, and `next` is `None` by design for a task
  that is not the plan's own (the close leaves `STATE:` and `## Next` alone). Observed closing I4
  at `a57555b` with U158 still the head of `## Now`. Wants the sentence to say which order it left
  alone, and a test that a stream's fold prints it (I4).

- `[import]` A Basis `2001` sweep is counted, not baked: the file states no station frame for its
  section — on `Дверь R-1` the section's own box (x −19…0, y 557…577.5) and the trajectory's corner
  (282.06, 555.56) agree in neither of the two candidate readings, 20 mm apart — so the 8 sweeps of
  the corpus stay in the report and the door frames' members are missing (I5).

- `[import]` A `.f3d` body whose profile is several disjoint pieces is not imported: one extrusion in
  the corpus states three rings that share no area (`Двойной_держатель_для_навески_SCARPI_4.f3d`,
  `#131`), and this document's body is one ring with holes, so the fitting is named rather than
  stored without two of its solids (I5).

- `[import]` A constructive body that would begin with a revolution is not imported: `Constrictive`
  begins with an extrusion, and no command evaluates boolean steps onto a baked base, so the trees of
  `Конфирмат` and `Полкодержатель_П_образный` are named. `Feature::Revolve` or a second command is a
  task of its own (I5).

- `[import]` `object.constructive.create` has no surface of its own: a file operation is the shell's,
  so the command is reachable through the API alone, as `object.mesh.create` is (I5, ADR 0291).

- `[import]` An end slot whose run follows a **shaped** end is counted, not made: a Basis cut whose
  profile opens at its run line is a slot into one straight end of the board, and the corpus's
  `Четв. 2х10` rebates sit on chamfered or rounded hardware plates whose run is drawn longer than
  any straight segment — the `Четв.` stands on a 28.75 mm Grass plate. `MachiningParams::Groove`
  holds one straight end, so the shape waits for a groove that may follow a ring segment (I6).

- `[import]` A Basis `4006` stays counted (`4006 cutout`): it is a cutting tool object in the model
  tree — its parent is a `1005` block whose material is «Вырез», and no board hangs under it — so
  there is no board to cut and the downloaded sets' 52 objects land in the report alone (I6).

- `[import]` 225 cuts of the downloaded sets state a profile outside the board's thickness and are
  counted (`a cut profile that leaves the board's thickness`): they belong to the plates of
  hardware documents whose profile is stated in that document's own frame, and nothing in the
  corpus proves the frame, so the reading stays a count until a sample settles it (I6).

- `[panel]` A notch is not a trim: the corpus's shaped boards are cut part-way along an end or on
  one side only (`КР 17`, `ДНО 17`, `СТ ЛВ 6`), while a trim cuts a whole end in or lets it out.
  Making such a board by hand is a contour edit or nothing, so the import keeps the ring as the
  outline and the card's four trims stay what they are (I6).

- `[import]` A folder import is not a capability: the shell imports one file at a time, and a shop's
  library is a folder tree of 6 810 documents — 4 016 `.fr3d`, 2 773 `.f3d` and 21 whose `FileType`
  this reader does not name — so bringing a set in stays a gesture per file until a folder gesture
  exists (I7).

- `[import]` 4 017 instances of the owner's sets name a component with no mesh: the program draws
  those from its own library, so the model is placed and empty in the scene, and the report counts
  the instances rather than the files (I7).

- `[import]` 18 906 drills belong to components no instance places, and 40 156 drill points of a
  pattern and 5 405 slots of a pattern are counted and never made: both wait for the frame of the
  instance that places the component to be a hole's basis, which the `[import]` entry above about a
  `.f3d` component's 472 holes already asks for (I7).

- `[import]` 78 documents of the owner's sets are 2-D marks only — a frame, circles, contour sets,
  markers and annotations, which are the hinge overlay schemes: they plan no node, and the report's
  counts are all this import can say about them (I7).

- `[import]` A body that is a cylinder stays the mesh it is: `Prototype::Cylinder` is drawn and placed,
  and a placed part whose surface is two circles of one radius is measured as one, but no command of
  this build makes a cylinder from numbers — the primitive holds a ball and a cone, and a box is a
  rectangle swept on Z — so the fit carries a box, a ball and a cone and counts the rest
  (`body::fitted`, ADR 0270). Wants a circle swept on Z as a primitive or a constructive body from a
  circle path, and then one arm in the fit; until then a dowel, a rail or a leg the file draws as a
  block arrives as triangles (K15).

- `[import]` A K3 body whose every face is degenerate arrives as an object that draws nothing: the
  reader's `build` keeps a one-triangle body (`81_1.k3` has two, which the element list names as no
  part), `object_mesh` drops the zero-area face on purpose, and since X155 the frame carries no
  drawable for it — so the node stands in the tree with no surface and no shadow and the log says
  nothing. What lands it: `body::build` drops a zero-area triangle where it makes one, and a body left
  with no triangle is counted in `Skipped` and named in the log instead of becoming an object.

- `[plan]` `plan/SESSION.md`'s `blocked:` has no writer: `cargo xtask task start` writes `nothing` and
  `task step` changes only `now:`, `run:` and `resume:`, so a session whose task waits for the owner
  cannot say so in the field that answers it — `cargo xtask status` then prints `blocked: nothing`
  for a task that is blocked, and the wait has to be smuggled into `now:`. What lands it: `blocked`
  among `task step`'s fields beside `edit::SESSION_FIELDS`, with `nothing` still the value a start
  writes (K29).

- `[ui]` `object.sweep.create` is reachable only through the API: the armed Sweep cell and the palette drive `object.sweep.from_paths` from two picked drawings, while the explicit section-and-stations form has no surface that asks for its data yet; a recipe or the assistant that already holds them reaches it by id (F3, ADR 0358).
- `[render]` The reservoir light-sample reuse is CLI and `final::Settings` only: the Render place passes the reservoir off and the Scene lights/Frame card have no switch or candidate-count row, so a maker who does not run the command line cannot turn it on. What lands it: a Render place switch and count row wired to the render settings the way the light-mix and photon-map controls are, with no document edit (Y29, ADR 0363).
- `[ui]` The procedural decor generator's window form has no `replace` tick and sends only a two-stop palette while `MaterialRequest::TextureGenerate` accepts 2..=4 stops, so replacing an existing texture from the window means changing the name or using the CLI/MCP `replace`; parquet and laminate board layouts are whole-cycle torus approximations, exact at 0°/90° and divided sheet sizes and within a few percent at arbitrary angles. What lands it: a replace checkbox, four palette wells and an exact millimetre lattice for boards (Y30, ADR 0364).
- `[ui]` Catalogue rule tables still show raw axis and result keys in the rule editor: O50 localized the registry labels and the rule editor's placement under Workshop standards, but the axis/result keys themselves remain developer text (`Q9` of O50). What lands it: EN/RU `Message` labels for every `RuleAxis`/`RuleField` key in `crates/ui/src/catalogue.rs::rule_editor` while keeping stored JSON keys unchanged, with a round-trip test (O50).
- `[catalog]` A package's declared supplier systems (`registry.json` `systems`) are read-only in O51: the catalogue card offers declared systems in its source pickers and explains when none exist, but there is no control to add, rename or remove a system declaration in Registries. What lands it: a Systems registry group/editor in the Registries tab writing validated `registry.json` systems with EN/RU labels, a picker, read-only gating and tests (O51, O50).
- `[assistant]` Saved assistant sessions keep attachment metadata (name, pixels, bytes, type) but not the image bytes, so a restored chat cannot resend a previous image; opt-in copying of attachments into the session store with size limits can wait (J47).
- `[assistant]` Continuing a restored chat on a process-backed assistant starts a fresh process with a digest of the prior transcript instead of resuming the exact process; exact process resume would need serialized process state (J47).
- `[render]` Dust light shafts use single scattering from directional key/sun, sky sun and point lamps only: area/rectangular emitters, emitting faces, sky dome/environment scattering, bounded volume boxes, multiple scattering, volume denoising, spectral/wavelength extinction, a separate penumbra control and saving the volume in the scene file are extension points named in `crates/final/src/volume.rs` and ADR 0412; no code starts on them without a new task/approval (Y76).
- `[render]` Camera look profiles are built-in generic presets and inline custom values only: a user look library (workspace/JSON presets, editing custom numeric look fields in the UI) is not implemented; the camera card offers the six clean-room `LOOK_PRESETS` plus Off, and a custom look can only be authored in the scene file. What lands it: a versioned workspace look library with its own UI surface and custom look editor, keeping the look inline (not by reference) in the scene (U241, ADR 0406).
- `[ui]` Context menus open with the pointer, but their rows do not yet take keyboard focus and move with the keyboard: ArrowUp/ArrowDown/Home/End/Tab inside an open `ContextMenu` or command-in-flight menu are not implemented; rows stay reachable by pointer and the accessibility tree. What lands it: a focused row index and key handling in `crates/ui/src/node_actions.rs`/`draw_menu.rs` sharing the `menu::show` row grammar with tests for arrows, Home/End, Tab and Escape (U253, ADR 0415).

- `[panel]` End profiles on cutout contours (`ProfileTarget::Cutout`) are refused at save since X177 (owner Q5, variant B) because `param`'s `build_profile_body` cannot cut them yet; a legacy scene still loads and is reported by diagnostics. What lands it: implement cutout-contour profile geometry in `param`/`mesh` with rectangular and contour cutout tests, then lift the refusal from `Project::validate_panel_profile`, the card block and the tests.
- `[import]` A K3 bent panel and a bent K3 profile long member do not map to `BentForm` yet: no measured K3 project in the corpus stores a bent panel (all panels in `72.k3`, `3.k3`, `81_1.k3`, `110.k3` and the rest are flat) and all measured profile members and plinths are straight, so the panel unit's `FormType`, `ArcChord`, `LinesArc` and `BendAxis` storage (including any 8.x type-14 trailer) and the `GetBentProf` guide length and radius are unmeasured. What lands it: a K3 project with one bent wall (`FormType` 2), one wall-arc (`FormType` 1), or the same project saved before and after bending, or its `TPanels`/`TParams` rows, and then a mapping onto `BentForm` and the bent profile guide; Basis bent panels and straight K3 profile and plinth members already import as entities (I9).
- `[render]` Per-lobe ray-visibility flags are deferred: a light carries the diffuse, specular and volume factors plus `cast_shadow` from Y96, but the inspector exposes no per-ray-type visibility switches (camera, diffuse, glossy, transmission, volume) and the renderer does not consume them until the later light tasks. What lands it: a visibility mask in the light model and card and its use in every NEE and BSDF-hit path (Y96, ADR 0424).
- `[render]` Light linking is out of scope for the light-settings track: lights carry no include or exclude lists and every receiver is lit by every light. What lands it: a per-light receiver set stored in the document and honoured by the light selector and shadow paths (Y96, ADR 0424).
- `[render]` Finite-size lights are sampled for direct lighting in the final CPU and GPU tracers (sun angle cone and point or spot radius sphere shell, Y98), but volume single scattering still uses each light's centre and axis as a delta source; a soft volume in-scatter estimator for a finite sun or lamp needs its own decision and remains open. What lands it: cone and sphere sampling in the volume in-scatter path with matching density, MIS and tests against a converged reference (Y98).
- `[render]` The viewport still caps lights and ignores the new Blender settings: `crates/render` takes the first 8 point lights, 4 areas and 1 sun and does not apply per-lobe factors, exposure, spread, area shape or normalize; the scene frame now carries every authored light and parallel settings, so the data is ready. What lands it: viewport light parity consuming the dynamic tables or an equivalent bounded viewport path with tests for extra lights and every setting (Y99, ADR 0428).
- `[render]` The photon map still ignores extra authored suns: photon emission starts from the key sun's plane only while direct tracing renders every sun. What lands it: photon emission from every sun table entry with matching density and MIS, then a multi-sun photon check (Y99, ADR 0428).
- `[render]` Volume in-scatter coverage is partial after Y99: `volume_factor` scales the existing key, extra-sun and point volume paths, but area lights, emitting faces, environment and HDRI lights and finite-size cone and sphere volume sampling remain open follow-up debt (Y98, Y99). What lands it: soft finite-source volume estimators for every light class with converged-reference tests (Y99, ADR 0428).
- `[render]` The reservoir path is not fully threaded with light settings: factors apply in `reservoir_target`, but `cast_shadow = false` and the key sun's factors on the BSDF-hit complement are not yet carried through the reservoir estimator. What lands it: pass the per-light visibility and factor mask into reservoir candidates and the BSDF-hit complement beside the Y29 reservoir budget (Y99, ADR 0428).
- `[render]` Volume scattering still has open gaps after Y94: rectangular area lights sample uniformly across the face without portal-guided sampling, multiple scattering is not modelled (single-scatter only), and dust relies on the image denoiser rather than a volume-aware denoise; finite-size sun cone and lamp radius volume sampling remain the Y98 and Y99 debt entries. What lands it: portal-sampled area volume, a multi-scatter estimator and volume-aware denoise tested against converged references (Y94, ADR 0429).
