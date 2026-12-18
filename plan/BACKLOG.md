# Backlog

One entry per task, stable id in front; a long entry may wrap onto indented lines. `[ ]` open, `[~]`
in progress (exactly one, in `## Now`, matching `plan/SESSION.md`), `[x]` done and in `## Done` with
the commit that closed it. Older entries are kept as a short tail so the current position reads at a
glance.

The `files:` hint names where the work starts and is required on every unfinished task: each path
must exist, so name a directory for a file the task creates. The hint is a hint, not a boundary: read
those files and their callers, not the workspace.

Order is the order of work. Renumbering is not allowed; a new task takes the next free id in its
phase. The first unfinished task in `## Now` is the one `STATE: task=` must name; `## Bugs` and
`## Next` are not part of that order.
Phases come from the shape-base plan; `cargo xtask task phase` owns this list:
`A` — contour
`B` — contour operations
`C` — sketch
`D` — panel variants
`E` — 2D primitives
`F` — revolution and sweep
`G` — 2D booleans
`H` — hardware and accessories
`I` — importing another program's formats: the Basis-Mebelshchik hardware sets, its scenes and the
  mounting information a fragment carries
`J` — MCP and the assistant: the tools an agent calls and the rules it obeys
`K` — the contract other programs read: the scene file's compatibility and the order package
`L` — scene lighting
`M` — a milestone's own work, numbered by the milestone it was filed against
`N` — the furniture product: its entity, the frame it reserves, the parts inside it and how they are
  placed
`O` — the materials catalogue and the workshop standards: the files a build reads for its numbers
`P` — the plan and `xtask` itself
`Q` — the prototype mechanism: the parts, the card, the dissolve and the library
`R` — the pre-release rename
`S` — a structural refactor that changes module boundaries only
`T` — the semantic classes: the registry table, its traits and the editors it gates
`U` — the UI: toolbars, drawing tools, view controls and icon resources
`V` — primitive parameters
`W` — solid booleans between bodies
`X` — a defect in behaviour that already shipped
`Y` — the final render: the tracer, the materials it reads and the image it writes

A defect is filed under `## Bugs` with an `X` id next to the feature that owns it. Its entry states
the observation, the expectation and the suspected cause, and never a guess at a fix that has not
been reproduced. Taking it moves the line into `## Now` at its place in the work order, so `STATE` can
name it; fixing it moves it to `## Done` with the commit, like any task.

## Now

## Bugs

## Next
- `[ ]` **J12** the profile becomes skill cards, and a card becomes a recorded prototype
  Why: ADR 0192 makes learning data: the workshop profile becomes skill cards and a card
   becomes a recorded prototype. The profile is settings (PROJECT.md, §Domain specifications)
   and there is no card, no record and no path from one to the other, so every build starts
   from the same defaults.
  Shape: A profile section in `ui::settings` seeded from the standards the build reads, a
   skill-card record that names materials, methods and gaps, and a recorded prototype a recipe
   instantiates. The model picks a card and fills its numbers; the geometry stays code, and a
   card that names a material the catalogue does not hold is a readable refusal.
  Done: A test edits the profile to an 18 mm board and asserts that a build through a card uses
   18 mm and that the inspector's `shelf_fit` follows; a card naming a missing material is
   refused with the material named; the document carries the card reference, not the card.
  `files: crates/ui/src/settings.rs,app/src/settings_store.rs,crates/catalog`

- `[ ]` **Q3** a drawer and a door are prototypes their hardware dictates, and a workshop authors its own
  Why: The owner, 2026-11-30: a drawer's construction is dictated by its runner, and a door's
   by its hinge. Shipping drawer variants as code is dead weight the day that runner leaves the
   market, and tomorrow's runner would need a code change; a workshop must be able to author a
   new drawer or door construction itself, without us. So a drawer and a door are not classes
   and no variant of one ships as code: they are recorded prototypes (ADR 0192) whose
   parameters are the numbers the mechanism gives — a runner's length, extension and side
   clearance, a hinge's cup, overlay and angle — instantiated by a recipe, and instantiated
   only while the record that dictates them is in the directory. This is the decision ADR 0268
   records as a clause; the mechanism itself is O32, the record is Q1 and Q2, the card J12.
  Shape: A prototype is data: a recipe over commands with typed parameters, named steps and a
   declared set of parameters a card fills. The mechanism — the runner's or hinge's class plus
   its rule table (ADR 0260) — supplies the numbers it decides, and the card fills only what
   the mechanism leaves open. A new runner type is a record plus a prototype and never a code
   change; a prototype whose mechanism record is gone is a readable refusal naming both, and
   nothing in the tree holds a drawer's construction as a class.
  Done: A test instantiates one drawer prototype twice from two runner records with different
   extensions and asserts the parts follow the mechanism's numbers, not a constant; a prototype
   whose runner record is missing is refused with both names; a new prototype is authored from
   the window and used without a code change; `cargo xtask ci` is green.
  `files: docs/domain/prototypes.md,docs/domain/classes.md,crates/model/src/class.rs,crates/catalog/src`
- `[ ]` **J34** Agent can create and edit render materials through commands, CLI/MCP and a skill
  Why: The owner requires the assistant to be able to do everything a person can with render
   materials: work with them and create them, with skills and commands for MCP. Today `z3l
   materials` has headless set/preview only; MCP exposes the command registry and query tools
   but no material-library create/edit surface, and `.pi/skills/material-authoring` covers
   tuning an existing record, not creating Surface/Light/texture/emboss assets or library
   operations. The owner confirmed full parity on 2026-12-18 (ADR 0323); the assistant must use
   the same surface as the UI and never write library files directly (ADR 0186 and AGENTS
   §4.11).
  Shape: Add the material operations needed for full human parity: listing/searching materials,
   libraries and textures; creating Surface or Light assets with explicit immutable type;
   editing every rendered channel including emboss settings and Light
   mask/temperature/directionality/near fade/two-sided; creating/importing/replacing/renaming
   textures and folders; duplicate/delete/standard override/reset; assigning materials to
   nodes; connecting/disconnecting external libraries; save library as/import archive; preview
   generation. Expose them through commands/CLI and MCP (command registry or a coarse material
   tool over the workspace library, decided in J34) with identical validation, backup, atomic
   write, refusal sentences and audit trail as the window; no private file mutation path.
   Update `.pi/skills/material-authoring` and add a material-library/asset skill if needed with
   workflows for creating materials, Light materials, textures, emboss presets/custom patterns
   and library operations, parameter ranges and safe recipes.
  Done: Tests: a skill-driven headless recipe creates Surface/Light assets, binds textures and
   emboss, assigns them, edits and deletes/duplicates/overrides/resets them,
   connects/disconnects and saves/imports a library package, and reads everything back through
   the query; invalid names/ranges/read-only libraries are refused with UI sentences; MCP and
   CLI produce identical results and backups; no direct library file mutation; every human
   material act is reachable by the assistant; skill files pass cargo xtask skills; cargo xtask
   ci is green.
  `files: .pi/skills/material-authoring/SKILL.md,crates/mcp/src/tools.rs,crates/mcp/src/server.rs,app/src/cli/material.rs,crates/materials/src,app/src/main.rs`

## Done

- `[x]` **U201** Material inspector: type-aware fields for Surface and Light with emboss card
  Why: After the asset types (U200/U201), renderer Light controls (Y18) and emboss generator
   (Y19) exist, the window needs type-aware inspectors: Surface shows base, decor with
   continuous angle, roughness noise, relief/normal, coat and emboss cards; Light shows
   emission, temperature mode, mask, directionality and near fade. A type is chosen at creation
   and never switched. Standard records remain overridable with Reset pulling embedded values;
   long explanations live in tooltips and ? help buttons (ADR 0319).
  Shape: Render the Surface and Light inspectors from their types, with the parameter audit
   applied: no dead controls, compact map slots, ? help buttons, icon shape/environment
   controls, disabled dependent controls with reasons, and readable field names in both
   languages. Add the Emboss card (preset, depth, scale, grain angle, seed, ridge/valley
   roughness); show/copy/remove standard overrides with Reset restoring embedded values; keep
   Save explicit and Reset restoring draft/override. Ensure each visible control maps to a
   renderer field added in U200/Y18/Y19.
  Done: Tests: Surface and Light inspectors show different field sets and no type switch; every
   visible field round-trips to a record and into renderer-facing data; standard override +
   Reset works; emboss controls change preview; both languages and minimum window size pass;
   cargo xtask ci is green.
  `files: crates/ui/src/material_window.rs,crates/materials/src,app/src/frame_tests.rs,crates/text/src/messages.rs` — `dae5e09`

- `[x]` **U203** Preview scenes: shapes, model presets, studio environments and camera reset
  Why: The owner asked for render previews as a flat picture, cube, sphere and a model such as
   a handle, support or carving; the owner confirmed on 2026-12-18 that preview models are
   ordinary textured meshes prepared later, embedded in a program resource folder beside the
   binary (our scene format or a render-ready mesh format that carries mesh/material/texture),
   and that swatch extras (live/pause, render once, resolution, pin selected asset) are
   probably needed. The current preview always draws a fixed plane/sphere/cube in one studio
   with no shape/environment/model selection. ADR 0322 records the decision.
  Shape: Extend the preview tracer and window view state: render one selected shape at a time
   (flat panel, cube, sphere, model) with built-in preview models loaded from a program
   resource folder (handle, support, carved overlay; ordinary textured meshes in our scene
   format or a supported render-ready mesh format) and a user-provided model; three
   environments (dark studio, studio room with softboxes/wall/floor, light studio); what V-Ray
   calls swatch extras — live/pause preview, render once, preview resolution and pin the
   selected asset — plus Reset camera. All controls are view state and never enter the
   document; the same final tracer draws each variant; missing models/textures are readable
   refusals; only preview models/texture resources are allowed, never supplier preview assets.
  Done: Tests: each shape and environment produces a visibly different preview; model picker
   uses built-in models and a user model with missing-file refusal; reset camera restores the
   starting view; no document revision moves; cargo xtask ci is green.
  `files: app/src/material_preview.rs,crates/ui/src/material_window.rs,app/src/frame_tests.rs` — `ed3e9a2`

- `[x]` **U202** Texture assets tab: folders, search, preview, replace and rename
  Why: The owner asked for a materials and textures window, with texture management separate
   from material settings and confirmed on 2026-12-18 that the library stays one `library.json`
   + shared `textures/` with relative paths (or a better identity if needed). Textures are
   indexed as assets from `textures/`; the role/color space is not stored on the asset because
   the material slot decides sRGB decor vs linear normal map. The window keeps the same
   tree/settings/preview rhythm as U198 (ADR 0319, 0321).
  Shape: Build the Textures tab over the folder package: its own folder tree of texture assets
   in shared `textures/` for standard/workspace/external sources, search/filter, preview on the
   same shape/environment controls, replace file, rename, move between folders and
   linked-material list. Paint sRGB for decor and linear for normal maps by slot; remove fixed
   Role from the asset; a rename/move rewrites all records that name the path atomically; keep
   backups and read-only external libraries; textures can be created, duplicated and referenced
   without dead metadata.
  Done: Tests: a texture can be created, renamed, moved between folders, replaced and
   referenced by a material; sRGB/linear decoding follows the slot; external textures are
   read-only; deleting/replacing keeps links readable; texture tree/search/preview passes in
   both languages; cargo xtask ci is green.
  `files: crates/ui/src/material_window.rs,crates/materials/src,app/src/main.rs,app/src/frame_tests.rs` — `06fc451`

- `[x]` **Y19** Procedural emboss: generated height, normal and roughness from EGGER-like presets
  Why: Furniture boards need visible relief without supplier normal maps: the owner supplied
   public examples of ST10, ST28, ST29, ST38 and ST36 and asked for a generator that captures
   the wood figure, not just parallel strokes. The owner confirmed on 2026-12-18: ship
   EGGER-like structures as built-in presets, expose raw generator settings so custom
   structures can be authored manually, calibrate initially against the owner's reference
   images and review/tune together later. The prototype and contact sheet are in
   target/design/emboss/ and docs/design/emboss.md; the tracer currently reads only decor
   luminance bump, normal map images and five roughness-noise patterns. ADR 0320 and 0324
   record the decision.
  Shape: Port the prototype to Rust: add an `Emboss` descriptor to the material record (`kind`
   built-in preset or custom, `scale_mm`, `depth_mm`, `grain_angle`, `seed`, optional
   ridge/valley roughness contrast, plus editable generator settings for
   bands/fine/warp/pores/cracks/knots); generate a periodic height field in millimetres
   (spectral noise, stream-function wood grain with knot deflections, aligned pores, cracks,
   knots), derive normal and roughness from it, cache generated maps by material revision, and
   make the tracer/preview read them. Ship built-in presets for the public EGGER-like
   structures (PG/HG/PM/SM/ST2/ST15/ST9/ST10/ST12/ST22/ST28/ST29/ST38/ST37/ST33/ST36)
   calibrated initially against the owner's reference images and public descriptions, with
   every descriptor field affecting the rendered result; no supplier images/maps are copied.
   The owner reviews the previews and finishes calibration together.
  Done: Tests: each preset produces a deterministic tileable normal/roughness map whose visual
   preview matches the class (pores/grain/knots/cracks); changing kind, depth, scale, grain
   angle, seed or contrast changes the traced picture; render cache invalidates on material
   revision; cargo xtask ci is green.
  `files: crates/materials/src,crates/final/src,crates/scene/src,app/src/material_preview.rs,docs/design/emboss.md` — `ecc19b6`

- `[x]` **Y18** Light material: emission-only type and renderer controls
  Why: The owner clarified on 2026-12-18 that lamps are separate scene light objects/entities,
   never a material; Light is an emission-only material type, created as Light and never
   switched from Surface, with only rendered controls. The current renderer has emission
   channels inside Base and no separate Light asset type, no temperature-to-RGB, emission mask
   sampling, directionality/spread, near-source anti-hot-spot fade or two-sided emission. The
   Light scope and units are recorded in ADR 0319/0323; lamps stay scene light nodes (ADR
   0036).
  Shape: Add an emission-only Light material asset kind with its own schema/validation: colour
   or temperature mode (converted to linear RGB), scalar intensity, emission mask texture
   (white emits, black hides, multiplied emission; add independent opacity/Compensate EV only
   if needed), directionality (angular spread), near fade start/end (local attenuation near the
   source; inverse-square outside stays fixed), and two-sided emission. Make the tracer sample
   emission surfaces as light sources with these controls; keep scene lamps as separate
   LightNode objects, never material variants. Tests must show each control changes the
   rendered radiance and that a closed sphere with outward normals emits in all directions with
   single-sided mode.
  Done: Tests: Light and Surface are distinct asset types; temperature mode maps Kelvin to
   expected RGB; mask texture scales emission; directionality changes angular distribution;
   near fade removes close-range overexposure while preserving far inverse-square; two-sided
   emission lights both sides; preview and final tracer agree; cargo xtask ci is green.
  `files: crates/materials/src,crates/final/src,crates/scene/src,app/src/material_preview.rs` — `660c50b`

- `[x]` **I8** K3 import does not treat a false stored name as the node's identity: it names from geometry and keeps the source name as a recorded alias
  Why: Owner, 2026-12-16: K3 itself had a bug where stored names were false and the kitchen may
   contain such names (groups called `81_1`, a countertop whose card looked like a generic
   object). U182 names only nodes the source left unnamed; a name the file states is kept even
   when the geometry contradicts it, so a wrong K3 label hides what the node is.
  Shape: In the K3 reader and the import plan, classify each node from geometry (panel kinds,
   outline, material, children) and compare with the source name; where the name is empty,
   machine-like or contradicts the geometry, assign the geometry-derived name and keep the
   source string as a recorded property/alias; top-level groups named after the source file
   should summarize their role. Do not invent brand/appliance words and do not rewrite material
   names; report mismatches in the import report and in the node card. Add a fixture with a
   misnamed panel/group and check the kitchen scene.
  Done: Tests: a K3 fixture with a group named `81_1` and a misnamed panel imports with a
   geometry-derived name and the source name retained beside it; a truthful name is unchanged;
   report counts corrected names; re-importing the kitchen shows readable identities; cargo
   xtask ci is green.
  `files: crates/import/src/plan.rs,crates/import/src/k3,crates/model/src/naming.rs,app/src/document.rs` — `0257408`

- `[x]` **U200** Surface material parameters and continuous grain direction
  Why: The parameter audit against V-Ray Generic and the current tracer found missing rendered
   channels (absorption, specular, bump, normal map/strength, decor projection, complete coat
   fields, all five roughness-noise patterns) and confusing fixed 0/90/180/270 quarter-turn
   buttons. The renderer already supports continuous `DecorDirection::Angle`; `turns` 0..3 must
   be normalised to one direction field at the next library schema bump. Dead V-Ray controls
   not read by the renderer must not be shown (ADR 0319).
  Shape: Add the missing rendered channels to the Surface inspector with ranges/defaults from
   the materials crate; remove emission from Surface (Light owns it later); replace
   quarter-turn buttons with one numeric grain angle 0..360° using `DecorDirection`; normalise
   `turns` to that field in the schema bump and validate input with readable refusals. Keep
   only controls the renderer processes; hide unsupported V-Ray controls (displacement, SSS,
   outline, material ID, multipliers, anisotropy, opacity cutout, general decay).
  Done: Tests: each new field round-trips through wire and changes the rendered/preview sample;
   continuous angle values produce rotated decor in the renderer; invalid ranges are refused by
   field; removed/unsupported controls are absent from the UI; schema upgrade covers the
   changed layout; cargo xtask ci is green.
  `files: crates/materials/src,crates/ui/src/material_window.rs,app/src/frame_tests.rs` — `29e532e`

- `[x]` **U199** Render material library operations: nested folders, rename, connect, disconnect and save library as
  Why: The owner asked for connected external libraries, disconnecting them, saving a library
   separately, renaming libraries, folders and materials, and nested categories. The owner
   confirmed on 2026-12-18: keep one `library.json` + shared `textures/` with relative paths
   (or choose a technically better identity if needed), save-as and external libraries are
   separate folders, optionally archives, imported by the same package reader; the structure
   must be plainly readable as a library. The current schema-6 library has one folder level and
   no save-as/rename/archive path. The decision is recorded in ADR 0319 and 0321.
  Shape: Implement the folder package: a library is a folder with `library.json` and shared
   `textures/`; records name pictures relative to that folder and texture assets are indexed
   from `textures/`; a rename/move of a texture rewrites the records that name it atomically.
   Save library as copies/writes a self-contained folder package with the same layout; external
   libraries connect to folders with that layout and stay read-only; an archive is an optional
   packaged form of the same manifest + textures layout, imported/exported by the same reader
   (never a second hidden format). Add nested folders, rename library/folder/material,
   connect/disconnect and save-as with clear target-node feedback, whole-library validation,
   atomic writes and byte-for-byte backup on edits; a refusal writes nothing. Bump the library
   schema for nested folders/storage changes and keep explicit old-file upgrade with backup
   (ADR 0096/0306). No document revision moves.
  Done: Tests: nested folders and renames round-trip; connect/disconnect external library,
   save-as folder package and archive import/export use one readable layout and refuse
   read-only or conflicting targets; texture move/rename updates material paths; old schema
   upgrades explicitly with a byte-for-byte backup; atomic writes leave no temp files; UI frame
   tests cover tree actions and target feedback; cargo xtask ci is green.
  `files: crates/materials/src,app/src/main.rs,crates/ui/src/material_window.rs,app/src/frame_tests.rs` — `0e70f13`

- `[x]` **U198** Render asset window: three-pane asset editor with tree, settings and preview
  Why: Owner, 2026-12-18: the material window is unfinished and inconvenient; the layout should
   follow the asset-editor experience (tree left, material settings dominant in the centre,
   preview right), with typed asset creation, separate folder creation, clear tooltips and
   compact map slots. The current window still has tiles in the middle, a narrow inspector,
   inline hint paragraphs and a Surface/Light switch. The HTML design draft in
   docs/design/material-manager.html was reviewed with the owner (ADR 0319).
  Shape: Split the window into a library tree (left), settings (centre) and preview (right);
   clicking a node selects it and never folds the tree, the chevron alone folds it. A folder
   selection shows its contents in the centre, a material selection shows its settings. Add one
   Create asset menu (Surface/Light, or Texture on the textures tab) separate from a folder
   action scoped to the selected node. Use compact icon buttons for map slots (ellipsis picker
   and trash icon), icon buttons for preview shape/environment and reset camera, tooltips and ?
   help buttons instead of inline prose; reserve the preview toolbar for live/pause, render
   once, resolution and pin (U203 implements their behaviour); remove all V-Ray mentions from
   UI text. Keep the bounded scrolls and minimum-size guarantees of X163/X164. U198 carries the
   layout and controls; U203 carries preview scene rendering.
  Done: Tests: tree selection and folder contents do not collapse the tree; Create asset shows
   Surface/Light (or Texture on the textures tab) and folder creation names its target node;
   tooltips/help carry the removed explanations; compact map slots have ellipsis and trash
   icons; layout fits 720x640 in English and Russian and keeps the opened rect while the
   pointer moves; cargo xtask ci is green.
  `files: crates/ui/src/material_window.rs,app/src/frame_tests.rs,app/src/ui_shots.rs,docs/design/render-assets.md` — `ca84345`

- `[x]` **X164** the material window never grows on its own while the mouse moves or frames repaint
  Why: Owner report, 2026-12-18: after X163 the material window opened on the schema-5 upgrade
   offer and widened itself on every mouse move until it filled the screen. Measured: the
   window content asks the resizable Window for its own available width/height (right editor
   column, banner, headers), and egui resize follows content with
   desired_size.max(last_content_size), so each repaint raises the minimum width and height by
   a constant step; the repaint a moving mouse causes makes the ratchet visible.
  Shape: Remove every available-size feedback loop in material_window.rs: size the columns from
   measured constants (LIST_WIDTH, SWATCH, field widths), let bounded ScrollAreas take the
   remaining height with auto_shrink([false,false]) and no available-derived max_height, and
   never set a child min/max width to ui.available_width() inside the resizable Window. Add a
   frame-level regression test that opens the material window in both languages and both states
   (standard catalog and schema-5 upgrade banner), moves the pointer over rows/fields/buttons
   for many frames and asserts the window rect never moves or grows; also assert a user drag
   still resizes the window in both directions.
  Done: Tests: the material window keeps the exact rect it opened at over 100 frames of pointer
   motion in en and ru, with and without the upgrade banner; a resize drag still changes the
   window in both directions at both ends; existing material window tests pass; cargo xtask ci
   green.
  `files: crates/ui/src/material_window.rs,app/src/frame_tests.rs` — `5459958`

- `[x]` **X163** Material window: the schema-5 upgrade blocks the start, the standard-material list does not scroll, and the layout is poor
  Why: Owner report, 2026-12-18: after U197 the material window is still unusable in practice.
   Starting with the owner's existing ~/.config/z3l/library.json (schema 5) shows the raw
   sentence 'declares schema 5; this build reads 6. Upgrade it explicitly...' instead of a
   clear in-window migration; the standard material list cannot be scrolled at all, so most of
   the 54 standard records are unreachable; and the layout of the window is poor. The U197
   pre-flight audit covered the new controls but missed these existing-list/layout failures and
   the owner-facing upgrade experience.
  Shape: Fix the material window after a fresh pre-flight ui-design audit written before the
   first edit: (1) the schema-5 library is met by a clear upgrade flow in the window or start,
   not a raw refusal sentence stranded in the status bar; keep the explicit-upgrade rule of ADR
   0306 unless the owner decides otherwise; (2) the library/folder list is one properly bounded
   scroll area that reaches every standard, workspace and external record and remembers its
   position, while the editor fields have their own independent scroll; (3) rework the window
   layout with measured widths and heights: preview, Save/Reset and fields fit the minimum
   width and height, long names and folders do not overlap, and the hierarchy of libraries,
   folders and records is readable; add headless tests for scrolling to the last standard
   record, selecting it, the upgrade offer visibility, and the fit at minimum size.
  Done: Tests: all standard records can be scrolled into view and selected in a headless egui
   frame; the schema-5 workspace shows a clear upgrade action and loads schema 6 after it; the
   window fits its minimum size with the longest record name and folder; both pre-flight and
   post-flight ui-design audits are in the task note; cargo xtask ci is green.
  `files: crates/ui/src/material_window.rs,crates/materials/src/wire.rs,crates/materials/src/store.rs,app/src/main.rs,crates/text/src/messages.rs` — `fece3b9`

- `[x]` **U197** Material window: Save and Reset, editable standard records, collapsible type folders, decor chips and preview orbit/zoom/reset
  Why: Owner report, 2026-12-18: editing EGGER H1277 ST9 Light Oak auto-saved after 0.4 s with
   no way back; the standard library is read-only; the library list is a flat run of records;
   the small chip of a decor record is white and never follows the draft; the 3D preview
   picture is static. The owner asked for Save and Reset, editable standard records with reset
   to the standard value, collapsible libraries with type folders (metal, wood, ...), a
   decor-aware chip, and orbit/zoom/reset on the 3D preview.
  Shape: Material records gain an optional group (schema 6, explicit upgrade from 2..5) and the
   standard library files each record into Metal, Glass, Wood, Plastic, Laminate, Paint,
   Wallpaper, Ceiling and Lacquer; the window groups each library into collapsible folders and
   each library folds too. Editing is explicit: Save writes the draft, Reset discards it; a
   standard record is editable by saving a workspace override under the standard id, Reset
   removes the override and returns the embedded record, and the list marks a modified standard
   record and draws its chip from the decor picture (and the draft while it is open). The
   preview carries view state (orbit drag, wheel zoom, Reset view) and re-traces when the view
   settles; the shell caches small decor thumbnails for the list.
  Done: Tests: standard override round-trips through Catalog and resets to the embedded record;
   Save/Reset window acts in a headless egui frame; folder groups fold and filter; a decor
   record's chip uses its picture and follows the open draft; the preview camera orbits, zooms
   and resets; cargo xtask ci is green.
  `files: crates/materials/src/material.rs,crates/materials/src/wire.rs,crates/materials/src/catalog.rs,crates/materials/src/standard.rs,crates/materials/assets/standard/library.json,crates/ui/src/material_window.rs,crates/text/src/messages.rs,app/src/main.rs,app/src/material_preview.rs` — `39fd8b3`

- `[x]` **X162** an open product frame is transparent for picking and picked only by its edges, without its contents
  Why: Owner report, 2026-12-18: clicking through an open product frame selects everything
   inside. SceneFrame::pick falls back to the envelope volume for every state, so a click in
   the empty space of the open piece returns the product and the shell highlights every part
   below it; an open frame must be transparent for picking except for its edges, and picking
   the frame itself must select it without its contents. A closed frame keeps picking as one
   object with its parts.
  Shape: An Open envelope leaves the volume pick and is hit only by its drawn lines (the base
   and top outlines plus the corner verticals) within the line pick radius, the way a chain is;
   closed envelopes keep the volume pick; band_hits skips the open envelope so a band over the
   empty space takes only the parts; a picked open product is highlighted by its envelope in
   the selection ink and not by expanding its descendants into the highlight list.
  Done: Scene tests: an open frame is not hit inside its empty volume, it is hit on an outline
   or corner line, a closed frame is still hit by volume inside, a band over the open frame
   skips the envelope shape; the shell highlights only the envelope for an open product and the
   parts for a closed one; an offscreen shot shows the picked open frame's dashed outline in
   the selection ink; cargo xtask ci is green.
  `files: crates/scene/src/lib.rs,crates/scene/src/ray.rs,crates/scene/src/band.rs,app/src/document.rs,docs/domain/products.md` — `d617198`

- `[x]` **U196** the selection colour and outline width are workspace settings with a thinner default
  Why: Owner report, 2026-12-18: the selection outline of a picked panel is too thick (2.25 pt)
   and neither its width nor its colour can be changed. The stroke is a constant in
   app/src/document.rs and the ink is the constant scene::SELECTION_LINE_COLOR, so every
   workspace gets one thickness and one cyan.
  Shape: A SelectionSettings section in the workspace settings (width in points with a default
   of 1.5, and an optional RGB colour with the default cyan left as None); the Viewport page of
   the Settings window draws a Selection group with the shared scrub for the width, the shared
   colour well for the ink and a reset button; the frame carries the chosen ink so apply_picks
   paints edges, chains and the face tint in it, the shell paints the outline and the rubber
   band at the chosen width in it, and a change re-uploads the scene.
  Done: Settings JSON round-trips the new section and sanitize clamps the width; the settled
   shell paints a picked panel's outline at the chosen width and colour and the band follows;
   an offscreen shot shows a custom thin red selection in both themes; cargo xtask ci is green.
  `files: crates/ui/src/settings.rs,crates/scene/src/lib.rs,app/src/document.rs,app/src/main.rs,crates/text/src/messages.rs` — `433fc5f`

- `[x]` **X161** a selected panel's edges take the selection ink and a screen-space outline, so a pick is visible
  Why: Owner report, 2026-12-17: selecting a panel shows almost nothing — its form edges keep
   the black ink and the screen-space selection outline paints line chains only, so only a
   faint 35% orange tint marks the panel.
  Shape: A picked drawable carries an explicit edge ink in the frame (the selection cyan, the
   boolean base its rose) that the renderer builds its edge buffer in, and the shell keeps the
   picked drawables' form edges of the uploaded frame and paints them with the same
   screen-space stroke the picked chains already use (dark underlay, then the bright ink).
  Done: Headless tests: picking a drawable sets its edge ink to the selection ink while an
   unpicked frame is unchanged, the base keeps its own ink, and the projected world edges land
   where the grid projects them; an offscreen picture of a picked panel was rendered and looked
   at; cargo xtask ci is green.
  `files: crates/scene/src/lib.rs,crates/render/src/lib.rs,app/src/document.rs` — `084a260`

- `[x]` **U195** the viewport anti-aliases its faces and lines with 4x multisampling
  Why: Hilo3D's raster antialiases its geometry; our viewport draws every frame at sample_count
   1, so a panel's silhouette and its ink lines step on every diagonal and shimmer while the
   camera orbits.
  Shape: A 4x multisampled colour and depth attachment for the scene pass while the
   single-sample colour texture stays the resolve target egui samples; every scene pipeline
   (opaque, translucent, source, line, edge, hidden edge, floor plate) declares the shared
   multisample state, and the shadow map and ground mask keep their own 1x targets; a read-back
   GPU test draws a slanted panel and asserts intermediate pixels on its edge.
  Done: An ignored GPU test reads back a slanted panel and finds blended pixels along the edge
   and its ink line; every ignored render test still reads its pixels as before; cargo xtask ci
   is green.
  `files: crates/render/src/lib.rs,crates/render/src/pipelines.rs` — `133e5ba`

- `[x]` **X160** material coat and decor settings reach the render and the preview alike
  Why: Owner report, 2026-12-17: a material's coat edited in the material window shows in its
   preview but not in the render. Measured: Library::compose(base, None) returns no coat even
   when the base record carries one (O18 kept it out), while material_preview::scene_of reads
   record.coat() directly, so a combined base+coat record — the record the window and materials
   set --coat write — draws its coat in the preview and Coat::NONE in every frame. The same
   audit found the preview drops the decor's fibre axis and default direction, and the window's
   Editing drops a record's decor direction on any edit.
  Shape: A base record's own coat is the coat of a base named alone, and a named finish still
   supplies the coat over it; scene_build, engine resolution and diagnostics then agree with
   the preview. The preview builds its decor with the record's fibre axis and default
   direction, as scene_build already does. The window's Editing carries decor.direction()
   through a round trip so an edit never erases it. Docs in nomenclature §7 say the same rule.
  Done: Tests in materials and app: a combined record composed as a base alone yields its own
   coat while a bare base still yields none, and a named finish overrides or supplies the coat;
   a scene frame built from a combined record carries that coat (the regression test that fails
   today); the preview scene's decor carries the record's fibre and direction; the window
   round-trips a record with a decor direction; cargo xtask ci is green.
  `files: crates/materials/src/library.rs,crates/ui/src/material_window.rs,app/src/material_preview.rs,app/src/scene_build.rs,docs/domain/nomenclature.md` — `fdf792a`

- `[x]` **U194** The workshop render-material library can be edited and previewed headlessly with a backup, and a scene recipe can carry an override
  Why: During the kitchen look tests, changing finish/roughness/coat/fibre settings required
   the material window or hand-editing `~/.config/z3l/library.json`; the satin finish was tried
   blindly across all wood panels and washed the wood. There is no headless `materials
   set/preview` or scene-local material override.
  Shape: Add `z3l materials set <id> --roughness ... --coat ... --finish ... --fibre-axis ...`
   with validation, dry-run, atomic backup of library.json and a clear readback, and `z3l
   materials preview <id> --out ...` using the material preview tracer; optionally add a
   `node.material.override` or recipe-local material record so a look can be reproduced without
   editing the workshop library. Never write an external/read-only library; name the file in
   errors.
  Done: Tests: a scratch workspace library changes one field, keeps a byte-for-byte backup and
   a second apply round-trips; an external/read-only or out-of-range value is refused by name;
   preview PNG is produced; recipe override reaches the frame without changing the workshop
   file; cargo xtask ci is green.
  `files: app/src/cli.rs,crates/materials/src/store.rs,crates/materials/src/material.rs,crates/ui/src/material_window.rs,app/src/material_preview.rs,crates/materials/src/library.rs` — `3df6f64`

- `[x]` **U192** Render crops and a batch/sweep mode make look iteration fast: crop a region and render a contact sheet of variants
  Why: During the kitchen session every look test rendered a whole 800x600 image from a
   hand-written Python loop, and end-face details were inspected by cropping the final PNG with
   PIL. There is no CLI crop/region render or batch sweep.
  Shape: Add `z3l render --crop x,y,w,h` and `--region <node>` (camera rays restricted to the
   rectangle/framed node, same tracer and exposure) and a `render-batch`/sweep mode from a
   manifest or repeated `--sweep key=v1,v2` for size/samples/studio/exposure/camera, writing
   numbered PNGs plus a contact sheet and JSON metadata. Keep errors per variant clear,
   stop/report nonzero if any variant fails geometry, and cap the job count by the same bounds
   as images.
  Done: Tests: crop/region produces the expected size and matches the full render over that
   sub-rectangle; a two-variant sweep writes two PNGs, a contact sheet and JSON; bad variant
   parameter refused by name; no document writes; cargo xtask ci is green.
  `files: app/src/cli/render.rs,crates/final/src/lib.rs,crates/final/src/job.rs,crates/final/src/image.rs,app/src/cli.rs` — `02cdef8`

- `[x]` **U193** Command help carries unit-explicit examples, and a dry-run catches placement-versus-length unit mistakes before a black camera
  Why: During the kitchen session `node.placement.set` took millimetres while
   `camera.aim.set`/`light.aim.set` targets and `Length` fields took micrometres; placing a
   camera at (2300,4300,1550) as micrometres produced a black frame, and light sizes were off
   by 1000. The schemas say the units but the trap is easy in JSON recipes.
  Shape: Add `z3l command <id> --example` (and `z3l commands --examples`) printing a valid
   minimal parameters object with unit names and a sentence, plus a `--dry-run` echo of each
   parsed parameter expanded with units; where a command accepts degrees or millimetres vs
   micrometres, report it in the echo and reject a value outside the physical bound with both
   names. Consider normalising Placement to millimetres or clearly suffixing every field;
   preserve compatibility and document the rule in the guide.
  Done: Tests: examples for node.placement.set, camera.aim.set, light.params.set and
   panel.edge_profile.set parse and dispatch on the sample scene; a misplaced-by-1000
   camera/light value is reported by dry-run/echo with a unit sentence; existing command
   schemas unchanged where possible; cargo xtask ci is green.
  `files: app/src/cli.rs,app/src/cli/commands.rs,app/src/cli/recipe.rs,crates/engine/src/commands.rs,crates/engine/src/guide.rs,crates/engine/src/param_echo.rs,crates/engine/src/lib.rs,crates/model/src/placement.rs,crates/model/src/lib.rs,crates/engine/src/parts.rs,crates/ui/src/placement_card.rs` — `d347197`

- `[x]` **Y17** the card edits a node's decor mapping beside the slot its material sits in
  Why: Y15 landed the field, the command and the frame's composition, and nothing draws a field
  for them: the capability is an `Api` row and the `[ui]` debt entry says why. Its place is
  beside the render material slot, and that slot is U129's, so this entry waits for it — a
  mapping row above which no material row stands is a field a person can move with nothing
  visible to move it against.
  Shape: One section on the panel card and one on the object card, below the material row U129
  adds: a scale (a length of board per picture width), the two offsets in the node's own
  axes and a quarter-turn switch, all in one edit scope so a drag of any of them is one undo
  entry; the record's numbers stand as the quiet value while no mapping is set, a clear row
  returns to them, and the section draws nothing when the node's record names no picture.
  The row moves from `Api` to `Card` in the inventory, and the debt entry leaves in the same
  change.
  Done: Tests: the card dispatches `node.decor.set` with the typed numbers and one undo entry per
  settled edit; a node with no mapping shows the record's numbers and the clear row clears the
  field; a node whose record names no picture draws no section; `cargo xtask ui-rules`,
  `cargo xtask plan` and `cargo xtask ci` are green, and the `[ui]` debt entry is gone.
  `files: crates/ui/src/panel_card.rs,crates/ui/src/object_card.rs,crates/ui/src` — `2a7ff44`

- `[x]` **Q2** the prototype mechanism is recorded as a decision, and the four open questions are the owner's
  Why: Sections 15 to 18 settle the three kinds, the section frame, the plane skeleton, the
   dissolve targets and the card, and no task may cite a decision that does not exist. Four
   questions are still open, so the record waits for the owner's answers.
  Shape: An ADR from sections 15 to 18, the draft trimmed to what was accepted, and the four
   open questions in plan/questions.md.
  Done: cargo xtask docs lists the record, section 18 keeps the seed list, and
   plan/questions.md carries the four questions.
  `files: docs/domain/prototypes.md,docs/decisions/README.md` — `a5397ce`

- `[x]` **Q1** a node can say it is a compartment, what kind of prototype built it, and that it is frozen by hand
  Why: The prototype work needs three facts the document cannot store today: which container is
   a section, which prototype and card produced a node, so a command works while the library is
   missing, and which released node the parent must no longer rewrite.
  Shape: Three reserved node properties validated by type: compartment (a flag), prototype.kind
   (case, fitout or assembly) and manual (a flag). A wrong type is readable error; a scene
   opens without the library.
  Done: A test round-trips a node carrying all three keys, a wrong type is a readable error,
   and a missing prototype library changes nothing in the load.
  `files: crates/model/src/properties.rs,crates/model/src/project/query.rs` — `948e303`

- `[x]` **J33** Update visual-render-check and scene-clean-materialize: geometry failures, silent --only, units, false K3 names and texture direction
  Why: The existing skills did not warn that `z3l render` can exit zero while a panel is
   missing, that `--only` can hide the failure, that errors need stdout+stderr, that K3 names
   can be false, or that `node.placement.set` uses millimetres while aims/Lengths use
   micrometres; the kitchen audit found all of these the hard way.
  Shape: Revise both SKILL.md files (under 200 lines): visual-render-check adds
   exit-code/stdout/stderr checks, fail-loud validation before trusting a PNG, crop/high-sample
   checks and never using `--only` as the sole verification; scene-clean-materialize adds
   units, geometry-vs-name lookup, K3 false-name check, texture direction/fibre axis and K3 end
   treatment notes and links to the new photo/recipe/geometry skills as appropriate. Keep all
   path and command references valid.
  Done: Both skills pass `cargo xtask skills`; the router and links are consistent; tests/docs
   gates remain green.
  `files: .pi/skills/visual-render-check/SKILL.md,.pi/skills/scene-clean-materialize/SKILL.md,AGENTS.md` — `5d6ce76`

- `[x]` **J32** Add the agent skill panel-geometry-feature for kernel-backed panel features, area checks and cache/undo/UI wiring
  Why: N38 showed the cost of not knowing the kernel envelope up front: concave spandrel
   profiles, adjacent/contour rings and overlapping cuts failed only at render time; dozens of
   failed compile/render cycles were spent before the safe convex-cutter envelope was measured.
   No skill collects the panel-feature pipeline and the kernel's boolean limits.
  Shape: Write `.pi/skills/panel-geometry-feature/SKILL.md` (under 200 lines) with the feature
   pipeline (`model` record/validation → project command/undo → param/cutter plan → mesh cache
   inputs → engine command/validation → UI card → docs/ADR/tests) and a kernel section: test a
   real `TruckKernel` body and volume early, prefer convex/overshot tools, avoid coplanar faces
   and overlapping adjacent cuts, expect contour/ring limits, and validate loaded files.
   Include the one-compile-before-propagation rule, normal-width tests and decor/cache checks;
   reference design-operation/place-capability/ui-design.
  Done: The skill passes `cargo xtask skills`, every named path/command exists, the router
   names it, and the checklist covers the failures measured in N38.
  `files: .pi/skills,AGENTS.md` — `2fec093`

- `[x]` **J31** Add the agent skill headless-recipe-workflow for safe and fast z3l run recipes, units and verification
  Why: The kitchen session spent many turns on temporary scripts and unit mistakes: recipes
   must use `$ref`, per-command units differ (Placement millimetres vs Length micrometres),
   dry-run checks parameters but not geometry, and stdout/stderr both carry errors. No skill
   records the safe recipe loop.
  Shape: Write `.pi/skills/headless-recipe-workflow/SKILL.md` (under 200 lines): copy the owner
   scene first; inspect with query/validate; one JSONL recipe per coherent change; check units
   per command; run `--dry-run`, then write a new output; verify geometry with U190 when it
   exists and otherwise a full render; capture both stdout and stderr and never trust `--only`
   alone; layer recipes for repeated looks; keep original untouched and record the final
   recipe/paths. Mention `cargo xtask task`/plan rules and when to ask the owner instead of
   guessing.
  Done: The skill passes `cargo xtask skills`; paths and commands exist; the router names it;
   its units checklist matches the actual command schemas and a test recipe on the kitchen copy
   validates.
  `files: .pi/skills,AGENTS.md` — `73d8e9b`

- `[x]` **J30** Add the agent skill render-photo-staging for lighting, camera, exposure and look iteration on a scene
  Why: The kitchen session's photo-real result came from staging, light ratios, exposure/studio
   balance, lens choice and contact-sheet comparison, not from the tracer; visual-render-check
   diagnoses defects but no skill teaches how to set up and iterate a photographic scene and
   finish a picture.
  Shape: Write `.pi/skills/render-photo-staging/SKILL.md` (frontmatter, under 200 lines) plus
   references for lighting rigs, camera/lens/framing, exposure/studio, material/finish look and
   contact-sheet iteration: start from a scene copy, inspect the scene, stage practical lights
   and window/sun, choose camera and lens, render small variants with a batch/crop command when
   U192 exists or the existing render flags, judge noise/denoise at high samples, and save
   scene + PNG with the exact settings. Name the existing commands and lifecycle; link
   visual-render-check for diagnosis and call the skill in AGENTS router.
  Done: The skill frontmatter passes `cargo xtask skills`; every path/command named exists; the
   router in AGENTS names it; a dry walkthrough on the kitchen copy reproduces the final
   camera, light, exposure and output path.
  `files: .pi/skills,AGENTS.md` — `1beee3c`

- `[x]` **U191** Scene queries are script-friendly: one node in full, JSONL and field selection, bounds/group filters and scene info/diff
  Why: During the kitchen audit I had to extract scene.json with a temporary Python script,
   walk the tree, compute world transforms and list panels by world bounds. `z3l query nodes`
   returns nested JSON with fixed fields and `--id` is rejected; there is no compact row
   output, outline-segment world coordinates, scene summary or diff.
  Shape: Add `z3l query node <id> --full` (placement, world matrix, outline segments with
   local/world coordinates, banding, profiles, machining, materials), `nodes --jsonl --fields
   ... --in-bounds x0,y0,z0,x1,y1,z1 --near x,y,z,r --under <id>`, and `scene info`/`scene diff
   <a> <b>` summaries; keep JSON output backward compatible and include a `--compact` mode.
   Every output is read-only and deterministic; print one row per line in JSONL.
  Done: Tests: JSONL parses one node per line with requested fields; bounds/near/under filters
   find the kitchen worktop 687 and round worktop 689; `query node --full` lists world outline
   segments and profiles; scene diff reports a moved node/added profile; existing query tests
   pass; cargo xtask ci is green.
  `files: app/src/cli/query.rs,app/src/cli/inspect.rs,app/src/cli.rs,crates/model/src/project/query.rs` — `18e1d1c`

- `[x]` **U185** A material's decor records its fibre axis, so along-length direction turns a portrait picture's grain along the panel's length
  Why: The six EGGER pictures are portrait (951x2048) with the fibre along the picture's long
   side (V, image height). Decor::uv3_with maps U to the panel's local X, so every panel with
   no direction shows grain along local Y (the width) and every upright door and worktop
   renders horizontal grain. U183 added DecorDirection but it labels the picture U axis as the
   grain, and the material library carries neither a fibre axis nor a default direction; K3
   records a texture direction per non-isotropic material/panel (wiki: Направление текстуры —
   Вдоль B, Вдоль D, По углу, Игнорируется).
  Shape: Give the material decor record an explicit fibre axis (width or height, defaulting to
   width for old files) and bump the material library schema/wire. Set EGGER workshop/standard
   records to height after checking each picture's own gradient; square standard wood stays
   width. Scene decor UV composes the record fibre axis with the panel direction so AlongLength
   puts the picture's fibre along panel local +X, AlongWidth along +Y, and Angle is measured
   from +X; clearing the panel choice returns to the record default. Add the field to the
   material window and panel card, read the K3 panel direction on import when present, and
   update the guide, wiki and the order package's grain column.
  Done: Tests: a portrait fibre-along-height decor with AlongLength varies its U across local Y
   (fibre runs along X) while the same decor AlongWidth keeps fibre along Y; a square
   width-fibre decor keeps its old UV; clearing returns to the record default; the material
   library schema round-trips and an older schema is refused/upgraded per ADR 0096/0306; the
   kitchen copy turns its doors' grain vertical; cargo xtask ci is green.
  `files: crates/materials/src/material.rs,crates/materials/src/wire.rs,crates/scene/src/decor.rs,crates/materials/assets/standard/library.json,crates/ui/src/material_window.rs,app/src/scene_build.rs` — `fecb9ab`

- `[x]` **U188** A compact view and camera picker in the viewport corner switches the active view's camera or standard view quickly
  Why: Owner, 2026-12-16: there is no fast way to switch the view camera; asked for a view
   selector in the view panel or a small dropdown in the corner of the scene. The corner
   currently holds the orientation cube, and the camera/render choice is far from the pointer.
  Shape: Place a small dropdown beside the corner orientation widget (visible in every split
   leaf or on the active leaf, decided with the UI skill) listing Free view, the authored scene
   cameras and the standard orthographic views, marking the leaf's current camera (§U184).
   Choosing an authored camera sets that leaf's view mode; switching standard views snaps the
   leaf without touching `active_camera` or the document; include a camera icon and keyboard
   access and keep it inside the corner even at the narrowest window.
  Done: Headless tests: two split leaves show independent selections; picking a camera changes
   only the active leaf; picking a standard view changes projection/framing without a document
   revision; the corner picker fits 640 pt and is reachable by keyboard; `cargo xtask ui-rules`
   and `cargo xtask ci` are green.
  `files: app/src/view_cluster.rs,app/src/view_layout.rs,crates/ui/src/view_flags.rs,app/src/document.rs,app/src/gizmo.rs` — `096f8a6`

- `[x]` **U184** Every view keeps its own camera, and the scene's active camera is only the render camera
  Why: scene_build::scene_camera(project, view) returns the document's active authored camera
   whenever project.active_camera() is set, and every tab and every leaf in app/src/document.rs
   calls it. Ticking the camera card's render toggle therefore replaces the camera of every
   viewport and every split view, and the cutaway rule reads the document active camera, unlike
   Blender and other editors where each view keeps its own camera and the active render camera
   is only the scene's render choice.
  Shape: Store a per-leaf CameraMode in app/src/view_layout.rs: Free, the leaf's own navigable
   camera, or Pinned Authored with an optional view-through-scene-camera state. The document's
   active_camera remains the render camera only. The camera card keeps the render-camera toggle
   and adds a per-view 'look from this camera' action with a pin/lock; navigating a non-pinned
   view releases it to Free, and a small camera badge and lock appear on that viewport. The
   viewport frame uses the leaf's effective eye for its own presentation and cutaway, while the
   final render and headless render keep the document active camera; the Render tab's camera
   choice stays its own. Choosing or leaving a view camera changes no document revision.
  Done: Tests: two leaves with different camera modes keep different cameras after activating
   another scene camera; ticking the render toggle changes no leaf's camera; a non-pinned view
   returns to Free when orbited while a pinned one stays; cutaway uses each leaf's eye in the
   viewport and active_camera in the final render; the scene still stores only active_camera;
   cargo xtask ci is green.
  `files: app/src/view_layout.rs,app/src/document.rs,app/src/scene_build.rs,crates/ui/src/camera_card.rs,crates/ui/src/view_flags.rs` — `5e7612a`

- `[x]` **U190** A scene can be geometry-checked before render, and run/render exit nonzero when a panel or node fails to build
  Why: During the kitchen session a profile passed dry-run and saved, yet its panel disappeared
   at render with exit code zero; `--only` could output a blank panel and mask the error;
   errors surfaced inconsistently and only at render. There is no headless geometry validation
   command.
  Shape: Add `z3l validate <scene>` / `z3l eval <scene>` that builds every panel/object through
   the geometry kernel and reports node id + failure sentence, with a nonzero exit code and a
   JSON mode; add `run --check-geometry` (or make run check after applying unless
   `--no-check`); make `render` exit nonzero whenever a visible requested node has no
   representable geometry, make `--only` fail loudly if its target cannot build, and keep
   output channels consistent (errors on stderr). Extend `inspect --geometry` with the same
   evaluation list.
  Done: Tests: a corrupted/unbuildable panel makes validate/run/render return nonzero with its
   id; a clean kitchen validates zero; render `--only` on a failed panel returns an error, not
   a blank PNG; validate has no writes; cargo xtask ci is green.
  `files: app/src/cli.rs,app/src/cli/render.rs,app/src/cli/recipe.rs,app/src/cli/inspect.rs,crates/param/src/lib.rs,crates/mesh/src/lib.rs` — `5d78f5c`

- `[x]` **U189** The end-profile card explains each refused edge and offers a one-click clear of its edge band
  Why: Owner, 2026-12-16: trying the 38 mm worktop edge 2 gave a cryptic `panel 687 cannot
   profile edge 2: the edge is banded`, and other edges could not be assigned; the maker could
   not tell why or what to do. The card currently rows every straight edge without showing
   band/bevel conflicts or an action to clear the band.
  Shape: Have the end-profile rows state their state visibly: a banded edge draws a sentence
   that the profile will trim/clear the band (after X159) or offers Clear band + Set profile in
   one action; a beveled/adjacent/contour edge says why in one short sentence before a number
   is typed, with a link/button to the conflicting feature. Keep radius field and section
   preview, show K3-like top/bottom radii if N39 has landed, and never show only a raw engine
   error toast after a blind edit.
  Done: Headless card test: a banded edge row shows the band reason and Clear band action, a
   beveled/adjacent edge shows its reason and no enabled radius field that would be refused, a
   free edge accepts a radius; messages exist in English and Russian; `cargo xtask ui-rules`
   and `cargo xtask ci` are green.
  `files: crates/ui/src/panel_card.rs,crates/text/src/messages.rs,crates/ui/src/panel_card.rs` — `a09e04e`

- `[x]` **U187** The context menu and a shortcut find and reveal the selected node in the scene tree
  Why: Owner, 2026-12-16: a selected object cannot be found quickly in the tree; the context
   menu needs a Find in tree action. The tree has search and filters but no reveal path that
   clears a filter, opens ancestors and scrolls to the selected row.
  Shape: Add one view-only Find in tree action in the node/viewport context menu (and a key
   from the shortcut inventory): clear any tree search/filter that hides the target, expand
   every ancestor, select the row and scroll the tree so the row is visible and marked. It must
   write no document revision and do nothing for an unselected/nonexistent node; echo the same
   action from the tree context menu and the scene tree search header.
  Done: Tests: with filters hiding the selection, Find in tree clears them, opens the
   ancestors, brings the selected row into the tree viewport and keeps catalog/document
   revision unchanged; unavailable with no selection; the inventory row and label exist in both
   languages; `cargo xtask ui-rules` and `cargo xtask ci` are green.
  `files: crates/ui/src/scene_tree.rs,crates/ui/src/node_actions.rs,crates/ui/src/editor/mod.rs,app/src/document.rs,app/src/side_panels.rs` — `df88675`

- `[x]` **U186** The inspector header names the selected node's kind and identity, and a group card says it is a group with its contents
  Why: Owner, 2026-12-16: selecting the countertop showed `81_1` and it was unclear it was a
   group; the card did not immediately say what type of object was selected. The owner asks for
   a clear short type/identity line in the header and icons for panel, group, object, camera,
   light, instance and drilling.
  Shape: Add one shared inspector header for every card: a small kind glyph, the kind word
   (Group / Panel / Object / Camera / Light / Instance / Drilling), the name, and for a group a
   one-line summary of its children and an Enter-group/selection action; show the imported
   source name beside a readable identity when different. Keep it on the first row above the
   rename field and one column wide; use existing icons or add documented SVGs with the icon
   rules. Test the header for every Node kind and the narrowest panel.
  Done: Headless tests show the kind word and glyph for each node kind, a `81_1` group says
   Group with a child count and an enter action, selection of a panel says Panel and its
   thickness/material identity; `cargo xtask ui-rules`, `cargo xtask skills` and `cargo xtask
   ci` are green.
  `files: crates/ui/src/editor/cards.rs,crates/ui/src/container_card.rs,crates/ui/src/object_card.rs,crates/ui/src/panel_card.rs,app/src/side_panels.rs,crates/ui/src/icons.rs` — `23fb2ac`

- `[x]` **N40** An end profile follows a contour ring and curved plan edges, including the rounded worktop 689
  Why: N38 models roundovers only on a rectangular outline edge; the declared-refusal
   `ProfileNeedsRectangle` means contour panels (including the 38 mm rounded worktop 689 and
   any curved plan corner) cannot carry an end radius. K3 applies an end treatment to the whole
   contour or to a side/corner of a closed contour, not only to four rectangle ends.
  Shape: Resolve a profile against a contour segment or a continuous ring path: build the swept
   rounded section along a straight or arc segment, blend adjacent profile segments at joints,
   reuse the mesh/kernel path selected by X159, and remove the rectangle-only refusal once the
   body evaluates. Extend cache inputs and decor mapping along curved edges; keep the profile
   editable per ring segment or added as one contour-wide treatment.
  Done: A contour ring with a straight and a curved segment takes a roundover on the whole
   path; the kitchen 689 rounded corner builds with the profile and no missing panel; a changed
   radius rebuilds the panel; undo restores the square edge; cargo xtask ci is green.
  `files: crates/model/src/panel/contour.rs,crates/model/src/panel_features.rs,crates/param/src/lib.rs,crates/mesh/src/lib.rs` — `a038b2f`

- `[x]` **N39** A postform end treatment carries K3's full section: top and bottom radii, shift, offset and length on a contour, insert or cutout edge
  Why: K3 wiki «Торцевые обработки» and operation 25 let an end treatment be a groove, chamfer
   or roundover with rT/rB, thickness-shift coefficient, offset and length, attached to the
   main contour, an insert or an outgrowth and to a side/corner or the whole ring, with its own
   finishing section. Z3L has one face-A Roundover relation on a rectangle edge; postformed
   worktops, profiled doors and edge treatments on a cutout cannot be authored or imported
   fully.
  Shape: Extend `EdgeProfile` (or a new end-treatment record) with the K3 parameter set that
   the owner confirms: top and bottom radii, shift/offset, length/segment span, target contour
   (main/insert/outgrowth) and optional finish section reference; make the kernel/mesh
   evaluator build the section along a line segment and later along a ring segment, keep
   nominal size and caching, expose it in the card and read it on K3 import where the file
   states operation 25. Keep the record optional and version per ADR 0096; write the ADR for
   the expanded record.
  Done: Tests: a rectangle edge with rT != rB, shift/offset and a partial length builds the
   expected section and volume; an insert/cutout profile round-trips in a scene and the order
   package; a K3 operation-25 sample imports to the record; an unsupported target is refused by
   name; cargo xtask ci is green.
  `files: crates/model/src/panel_features.rs,crates/param/src/lib.rs,crates/model/src/panel/mod.rs,docs/domain/panels.md,crates/ui/src/panel_card.rs` — `af8e334`

- `[x]` **X159** An end profile is a smooth postform radius that trims the edge and can be set on every worktop edge K3 profiles
  Why: Owner, 2026-12-16: on the 38 mm worktop, edge 1 with a 10 mm profile drew two straight
   broken lines instead of a visible radius; trying edge 2 gave `panel 687 cannot profile edge
   2: the edge is banded`, and the other edges could not take a profile either; the band still
   sticks out and the profile should cut it. K3 wiki «Торцевые обработки» describes end
   treatments with type (паз/скос/скругление), top and bottom radii (rT/rB),
   shift/offset/length, on the main contour or inserts, whole contour or sides, and
   colour/section inclusion; Z3L has only a two-tangent face-A Roundover on one or two
   non-adjacent unbanded rectangle edges and refuses contour rings.
  Shape: Read the K3 pages «Торцевые обработки», «Установить/Прочитать торцевую обработку» and
   the panel parameter card, record their exact model and cite them in the task note. Make
   Roundover a real smooth arc (analytic or enough segments/mesh path, not two chords), allow
   it on any rectangle edge including a banded one (the profile trims/consumes or replaces that
   edge band with a clear rule), and make adjacent edges and the 38 mm worktop edges 2/3/4 work
   in the kernel or via a mesh-based body; keep the nominal outline/size, undo, cache and
   side-face decor mapping. Record the measured kernel rule and the fallback for edges it still
   cannot build.
  Done: A 38 mm x 1704 mm worktop edge with radius 6 mm has a smooth curved section in the mesh
   and render, not two straight chords; profiling a banded edge trims/removes the band and
   leaves no sticking-out strip; at least the front and end edges of 687 take the profile
   (adjacent/contour limits are named only if measured); the K3 wiki pages are cited in
   plan/notes/X159.md; tests cover radius, band, mesh smoothness, undo and cache; cargo xtask
   ci is green.
  `files: crates/model/src/panel_features.rs,crates/model/src/panel/mod.rs,crates/param/src/lib.rs,crates/mesh/src/lib.rs,crates/engine/src/panel_cmds/panel.rs,crates/ui/src/panel_card.rs,docs/decisions/0308-an-end-profile-is-a-face-a-roundover-on-a-rectangular-panel.md` — `30fd681`

- `[x]` **X158** Moving or editing any node in the large kitchen stays interactive and does not rebuild or upload the whole scene
  Why: Owner, 2026-12-16: moving any object, shifting a panel or changing any parameter freezes
   the whole program; every revision lands in `Document::refresh`, which re-evaluates the frame
   and uploads it, and the kitchen has 3 632 nodes. A drag or a numeric edit must not pay for
   every unchanged node on every pointer frame.
  Shape: Profile the kitchen move and a parameter scrub: separate evaluation, pick/overlay and
   GPU upload; keep the mesh/evaluation cache and reuse unchanged drawable buffers or upload
   only changed nodes and transforms; carry a node preview in view state/edit scope (one
   command on release, one undo entry) and avoid a full `refresh` per drag frame; defer
   non-visual work where possible. Record the before/after timings and node/buffer counts in
   docs/performance.md.
  Done: A drag of a panel/object and a parameter scrub over the kitchen copy stays under a
   frame budget with no full scene evaluation or upload per frame; unchanged cached meshes are
   not rebuilt; the release commits one revision and one undo entry; perf probes in
   docs/performance.md carry the measured numbers; cargo xtask ci is green.
  `files: app/src/document.rs,app/src/scene_build.rs,crates/mesh/src/lib.rs,app/src/translate_gizmo.rs,app/src/rotate_gizmo.rs,app/src/scene_snap.rs,docs/performance.md` — `bd6248e`

- `[x]` **X157** A viewport click picks the visible countertop under the pointer, not a hidden hole, fastener or covered part
  Why: Owner, 2026-12-16: clicking the countertop picked a hole, then another hidden detail,
   and only the third click in another place selected the countertop; another click picked a
   fastener or hole. The visible surface under the ray and the picked document id disagree, and
   hidden/internal geometry wins over the rendered countertop.
  Shape: Reproduce with the kitchen saved camera and a probe grid over panels 687/689: compare
   the rendered hit (panel and surface) with `Document` picking at each point. Make picking
   test only visible drawables and the same cut/clipped geometry the frame renders, respecting
   hidden flags and cutaway, so a hole or fastener inside or behind a surface cannot win and
   the nearest visible face resolves to its owning panel/object; keep outer-enclosure clicks
   and double-click entering a level. Add regression points for a panel over a
   hole/fastener/hidden part and the kitchen countertop.
  Done: Tests: a ray through a countertop over a hole or hardware returns the countertop; a
   hidden node inside or behind it is never picked; a ray through an actual cutout returns the
   cutout rule (no hit or the exposed panel behind it as decided); the kitchen camera probe
   selects 687 or 689 on the first click; cargo xtask ci is green.
  `files: app/src/mesh_pick.rs,crates/scene/src/lib.rs,crates/ui/src/editor/selection.rs,app/src/document.rs,crates/render/src/geometry.rs` — `ab6a353`

- `[x]` **X156** Opening a large imported scene shows a progress state at once and keeps the window responsive
  Why: Owner, 2026-12-16: pressing Open on the 13.4 MB kitchen does nothing visible for a long
   time; the scene is slow to open and there is no reading/busy indicator. `Document::open` /
   `open_tab` call `SceneFile::read` synchronously before a tab or first frame exists, so the
   window cannot paint progress or answer input while the container is read and evaluated.
  Shape: Paint an opening state immediately when a scene is opened: file name, stage (reading
   bytes / decoding / first evaluation) and a spinner or determinate bar where bytes are known,
   with Esc/Cancel, then install the tab when ready. Read/parse/decode off the UI frame or in
   bounded slices and report the stages; keep the existing single-document swap and errors
   readable in the opening state. Measure time to first paint and total open on the kitchen
   copy and record both.
  Done: A headless test drives a delayed reader and sees the opening state painted before
   completion, with progress moving and cancel leaving the old tab active; the kitchen opens
   with a measured time to first paint and without a frozen window; cargo xtask ci is green.
  `files: app/src/main.rs,app/src/document.rs,crates/ui/src/home.rs,app/src/tabs.rs,crates/project/src/lib.rs` — `4dc4ae6`

- `[x]` **N38** A panel end profile carries a radius across its thickness for postformed worktops, and the end face maps decor along its edge
  Why: The imported kitchen's worktops are 16 mm slabs with square cut ends. panel.bevel.set
   only cuts a planar wedge at an angle across the thickness; there is no radius, roundover or
   postform section, although K3 worktops are postformed with radiused ends. Existing
   EdgeBanding is a thin strip whose material the renderer ignores and which cannot coexist
   with a bevel, and the worktop end faces read planar (x,y) decor so the texture is stretched
   across the thickness.
  Shape: Add a panel end profile keyed by an outline EdgeRef: at first Roundover { radius } (a
   circular arc across the thickness), with the profile vocabulary open to a bullnose/postform
   section. Commands panel.edge_profile.set and panel.edge_profile.clear validate the radius
   against the thickness (at most half the thickness for a full roundover, positive), the
   kernel sweeps the profile across the end instead of a rectangular core face, and mesh
   bounds, caching, export and CNC see the same derivation. The panel card's Shape section gets
   an end-profile row with a section preview and radius field; curved and flat end faces map
   the decor along the edge's length rather than stretching planar UVs across thickness. The
   rules for profile/banding/bevel conflicts and a flat-end fallback are decided with the
   geometry task.
  Done: Tests: a 16 mm board with radius 3 mm roundover has a curved end profile in the mesh
   with nominal overall bounds; radius zero clears and radius past half thickness or over a
   banded edge is refused by name; an edge strip decor on the end face runs along the edge
   length and does not stretch across thickness; a profile round-trips in a saved scene and in
   the order package; undo restores the flat end in one entry; cargo xtask ci is green.
  `files: crates/model/src/panel_features.rs,crates/param/src/lib.rs,crates/mesh/src/lib.rs,crates/engine/src/node_cmds.rs,crates/ui/src/panel_card.rs` — `383742c`

- `[x]` **U183** A panel's material carries a texture direction like K3: along length, along width or at an angle
  Why: K3 lets a panel's material set the texture direction for non-isotropic decor: along
   length (Вдоль B), along width (Вдоль D), or at an angle (По углу), with a drawer/front
   switch for texture panels; Z3L has a decor turn count and a per-node mapping, but no
   panel-material direction choice and no arbitrary angle, so grain direction is not authored
   the way a workshop expects.
  Shape: Extend the panel's decor direction as document data: a typed direction along length,
   along width or angle in degrees, stored beside the panel's material slot and mapping, with
   the existing quarter-turn mapping kept for compat; the frame computes one rotation for the
   decor UV from it, the material record may name a default direction for anisotropic decors, a
   command writes it in one undo entry, and the panel card exposes the three choices where the
   material is chosen; the guide and the wiki note the K3 behaviour and the ADR records the
   angle limit and the mapping composition.
  Done: Tests: a striped decor on a panel shows stripes along the panel's length for along
   length, across it for along width, and at the stated angle for angle, in both the frame UV
   and the tracer picture; the direction round-trips in a saved scene; clearing it returns to
   the record default; an angle outside the accepted range is refused by name; cargo xtask ci
   is green.
  `files: crates/model/src/decor.rs,crates/model/src/panel/mod.rs,crates/engine/src/node_cmds.rs,crates/ui/src/panel_card.rs,crates/materials/src/material.rs,crates/scene/src/decor.rs` — `c6a56a6`

- `[x]` **U182** Imported objects get meaningful names, and the scene tree finds nodes by geometry and missing material
  Why: The U170 kitchen had 3 497 nodes called Part N, so a person or the assistant could not
   tell the fridge from a shard without rendering isolated groups; the tree has no search or
   filter by geometry kind or missing material.
  Shape: An import naming pass names a node from what the geometry is when the source has no
   name (panel, board, profile, cylinder, sphere, frame, mesh with its size; a tableware or
   appliance template only when the source states it), never inventing a brand; one command
   accepts a pattern or the import's names, and the scene tree gains a search field with
   filters for geometry kind, missing render material and hidden state, showing counts. The CLI
   nodes query from the inspection task carries the same names and filters.
  Done: Tests: a fixture of an unnamed panel, a path shard and a mesh with no name receives a
   readable name after import while a named node keeps its name; the tree search finds a node
   by a substring, by missing material and by geometry kind; a count equal to the filtered rows
   is shown; cargo xtask ci is green.
  `files: crates/import/src/plan.rs,app/src/document.rs,crates/ui/src/scene_tree.rs,crates/ui/src/node_actions.rs,app/src/cli/query.rs,crates/engine/src/read.rs` — `1eb8b56`

- `[x]` **U181** A material library of another schema is reported by name and can be upgraded to the current layout
  Why: U170 moved `library.json` from schema 2 to 3 and the owner's six EGGER records silently
   stopped loading until the version was edited by hand; before 1.0 ADR 0096 refuses an old
   loader, so a shop sees a refusal but has no path forward in the program.
  Shape: `materials::Store` gains a version probe and an explicit conversion that writes a
   schema-current copy after backing up the old file (legal only if the owner amends ADR 0096
   for a workshop library; otherwise keep the refusal and add the file/versions sentence to the
   material window). The shell shows the refusal in the status bar and the material window with
   a button to convert or start from the standard set, and `z3l materials` reports the same
   sentence; never converts silently and never overwrites the only copy.
  Done: Tests: a schema-2 workshop library with a valid record is reported with both version
   numbers and a backup file path; the conversion command writes a schema-current file that
   loads with the record preserved and leaves the original beside it; declining leaves the file
   byte for byte as it was; the material window shows the same sentence; `cargo xtask ci` is
   green.
  `files: app/src/materials_watch.rs,app/src/settings_store.rs,crates/materials/src/store.rs,crates/text/src/messages.rs,crates/materials/src/wire.rs` — `b65e5cb`

- `[x]` **U180** The shell can save what the viewport draws as a PNG
  Why: U170 opened the editor with `niri` and captured the real window with `grim` to show the
   result because the program has no command to save the viewport picture; the offscreen shot
   path lives only in `#[cfg(test)]` shots.
  Shape: A shell action and CLI subcommand that draws the active tab's viewport frame with the
   same `render::ViewportRenderer` and camera, including the active authored camera when
   present, and writes a PNG through the existing image writer; it never touches the document,
   the selection or the undo history, reports a machine with no device as a sentence, and
   reuses the preview port rather than creating a second renderer. Put it in the View or File
   menu beside the render picture doors and document it in the guide.
  Done: Tests: a headless frame with a device writes a PNG of the requested size from the
   active camera and leaves the document revision and dirty flag unchanged; a request without a
   device is a readable refusal; the viewport picture and the headless preview of the same view
   agree on a flat board's colour; `cargo xtask ci` is green.
  `files: app/src/preview.rs,app/src/document.rs,app/src/main.rs,app/src/file_menu.rs,app/src/ui_shots.rs` — `98b888c`

- `[x]` **U179** A render preview can frame one node or group and hide named nodes for diagnosis
  Why: U170 diagnosed garbage and coplanar noise by deleting every other root group on scratch
   copies, rendering each to a PNG and stitching a contact sheet; neither `z3l render` nor the
   MCP preview can frame or hide a chosen node.
  Shape: Add `--only <node>` (and repeated `--hide <node>`) to the headless render and the
   preview request, evaluated on a copy of the frame with no document mutation: `--only` frames
   the node's bounds and keeps it and its descendants, `--hide` omits the node's subtree, and a
   node id not in the scene is refused with the id. The MCP `render_preview` takes the same
   optional selector fields so a model can inspect one cabinet group; the default picture stays
   the full scene.
  Done: Tests: `render --only` on one cabinet group produces a picture whose non-background
   pixels occupy a larger share than the full-scene draft and the document revision is
   unchanged; removing the selected node is refused; a hidden wall leaves the image; CLI and
   MCP preview accept the same selector; `cargo xtask ci` is green.
  `files: app/src/cli/render.rs,app/src/cli.rs,crates/mcp/src/preview.rs,app/src/preview.rs,crates/engine/src/read.rs` — `19121a2`

- `[x]` **U178** A command lists the render materials of a workshop with their library, ids and channels
  Why: U170 had to read `~/.config/z3l/library.json` and
   `crates/materials/assets/standard/library.json` by hand to know that standard Gold was id
   1000001 and EGGER Light Oak was id 1; `query materials` lists catalogue boards, not render
   library records.
  Shape: A read question and a `z3l materials` line that list the merged `materials::Catalog`:
   global id, name, library origin (standard/workspace/external), read-only flag, base channels
   and a compact decor/roughness summary, with optional `--library`, `--name` and `--id`
   filters and a short list mode. It reads the workshop folder when present and the embedded
   standard set always, reports a refused library as a sentence rather than an empty list, and
   is available to the built-in assistant through the MCP `query` tool from the same read
   function.
  Done: Tests: the list contains standard and workspace records with their global ids and
   origins; `--name gold` finds the standard Gold and a filter by library excludes the others;
   an unreadable workspace library is reported by path; CLI and MCP list the same rows; the
   command writes nothing; `cargo xtask ci` is green.
  `files: app/src/cli.rs,app/src/cli/query.rs,crates/engine/src/read.rs,crates/materials/src/catalog.rs,crates/materials/src/standard.rs` — `d67e0a0`

- `[x]` **U177** A camera and a light can be aimed at a point and staged from presets
  Why: U170 aimed the kitchen camera, sun, window, fill and two point lights with hand-computed
   quaternions in a Python script because `camera.create` and `light.create` take only a raw
   quaternion and every light must be created one by one.
  Shape: Optional `look_at` on `camera.create` and `light.create` (eye in placement, target
   point in world or parent frame) computes the same unit basis the still-life helper uses and
   refuses a coincident target; add `camera.aim.set` and `light.aim.set` to re-aim an existing
   node, and named presets that create a small rig (sun, window area, fill area, warm ceiling
   point, pendant point) with bounded defaults. The guide and CLI show one aiming convention
   for camera local `-Z` and sun local `-Z`, and the card can type a target instead of Euler
   values.
  Done: Tests: a camera created with `look_at` has its forward on the target and its up near
   +Z; a light created with `look_at` emits towards the target; a coincident target is refused;
   the room preset creates the named lights with the documented roles and powers; one undo
   takes a preset rig back; `cargo xtask ci` is green.
  `files: crates/engine/src/scene_cmds.rs,crates/engine/src/guide.rs,app/src/cli.rs,crates/ui/src/camera_card.rs,crates/ui/src/light_card.rs` — `057f5c5`

- `[x]` **U176** A room shell command creates walls, floor, ceiling and a framed window opening without a catalogue board
  Why: U170 built the kitchen room with twelve manual `panel.create` commands, one catalogue
   ItemId (`1-308`), hand-computed quaternions for wall planes and four split side-wall panels
   around the window; an imported scene has no catalogue board to borrow for walls.
  Shape: One command that takes the room bounds, wall thickness, the side that is cut away and
   zero or more rectangular wall openings (side, horizontal and vertical extents, optional
   frame and glass), and creates the wall, floor and ceiling solids with render-material slots
   independent of the board catalogue; the window gets jamb, sill, head and glass with no
   coplanar faces, and the near side is marked for the cutaway property. The command is in the
   scene family, is listed in the inventory and the guide, and is one undo entry;
   `object.cuboid.create` stays the primitive box.
  Done: Tests: the command builds a room with a window opening and the glass does not overlap
   the wall faces coplanarly; all surfaces carry render-material slots and no catalogue id is
   required; a window outside the wall is refused by bounds; one undo removes the shell; the
   guide/inventory check passes; `cargo xtask ci` is green.
  `files: crates/engine/src/scene_cmds.rs,crates/engine/src/object_cmds.rs,app/src/cli.rs,crates/ui/src/inventory.rs,crates/model/src/primitive.rs` — `904471e`

- `[x]` **U175** A wall can be cut away from the camera and the cutaway is saved in the scene
  Why: U170 had to omit the camera-side walls from the kitchen because the editor's hidden flag
   is session state and does not travel in the scene file; a reopened scene with all four walls
   would block the interior again.
  Shape: A saved cutaway property on a wall panel or room group (not the transient hide flag):
   the node stays visible in the tree and in an outside view, and the frame omits it when the
   active camera is on its outer side; one command `node.cutaway.set` writes the property in
   one undo entry, the frame follows the active camera without a document write, and the wall
   builder sets it on near-side walls by default. Alternatively a session cutaway plane stored
   in workspace settings if the owner chooses that shape; no hidden-state leakage into the
   document.
  Done: Tests: one wall with the cutaway property disappears from the frame when the active
   camera stands outside it and returns when the camera moves to the room side; the property
   round-trips in a saved scene and survives undo; an ordinary hidden node keeps its
   session-only behaviour; `cargo xtask ci` is green.
  `files: crates/model/src/properties.rs,crates/model/src/object.rs,crates/model/src/panel/mod.rs,crates/ui/src/view_flags.rs,app/src/scene_build.rs` — `43918ca`

- `[x]` **U174** Inspect names import leftovers and coplanar overlapping faces before they render as black noise
  Why: In the U170 kitchen the old wall panels shared a face plane with cabinet backs and
   rendered as black noise, and 2 837 tiny path and plane objects cluttered the tree; `inspect`
   reported no finding for either and only `connection_stack` warnings existed.
  Shape: Add inspected findings: `import_leftover` for a scene summary of closed paths, meshes
   under 5 mm, flat fragments and empty containers, and `coplanar_faces` for two panels or wall
   faces whose world planes agree within 0.05 mm and overlap by more than a stated area, naming
   both nodes, the axis, the plane and the overlap. The findings are warnings, refuse no load,
   share one threshold table, and reach `z3l inspect`, the MCP `inspect` tool and the assistant
   findings panel from one rule function; no geometry is edited by the rule itself.
  Done: Tests on a fixture with two overlapping wall panels at the same y, a clean pair of
   touching shelves and a scene with path and micro-mesh objects: the overlapping pair is named
   with both ids and the plane, clean contacts produce no finding, leftovers are counted once,
   CLI and MCP answers match, and a clean fixture still passes with no finding; `cargo xtask
   ci` is green.
  `files: crates/engine/src/inspect.rs,crates/engine/src/diagnostics.rs,app/src/cli/inspect.rs,crates/mcp/src/tools.rs` — `31d0c70`

- `[x]` **U173** Bulk commands select nodes by kind, geometry, size, group or material and edit them in one undo entry
  Why: U170 built an 818-line recipe with hundreds of one-id `node.material.set` and
   `node.delete.many` inputs because a scene has no selector: assigning one material to a whole
   cabinet group or deleting every path object needed Python to enumerate ids.
  Shape: One serializable node selector shared by bulk commands: kind
   (panel/object/container/drilling/camera/light), geometry kind, a subtree root, bounds bounds
   in millimetres or a size threshold, material id or missing material, and a name substring;
   `node.material.set_many` assigns base and optional finish to every match, `node.delete.many`
   accepts the selector as an alternative to an explicit list, and `node.rename_many` or a
   rename pattern if the tree task needs it; one edit scope, one undo entry, a dry-run report
   of match count and ids, and a refusal naming an unknown selector key. Single-node commands
   stay the primitive and the selector is executed through the same project mutations.
  Done: Tests: one `node.material.set_many` paints a cabinet group's panels and objects and one
   undo takes it back; one delete selector removes every path object and no mesh above the
   threshold; an empty match writes nothing and says so; a selector naming an unknown field is
   refused by field name; `cargo xtask ci` is green.
  `files: crates/engine/src/node_cmds.rs,crates/engine/src/commands.rs,crates/engine/src/session.rs,crates/ui/src/inventory.rs` — `258246e`

- `[x]` **U172** A scene query reports every node's geometry, bounds and material, and flags import leftovers
  Why: U170 kitchen cleanup needed extracting scene.json and parsing binary assets by hand:
   `query tree` names nodes without geometry or bounds, `bounds` takes one id, and the 2 594
   path objects and 243 micro meshes were only found with an external script.
  Shape: Extend the read model with `nodes`: one row per node with id, name, kind,
   parent/group, geometry kind (path/asset/feature/primitive), vertex and face counts, local
   and world bounds in millimetres, material id or none, and the render material id; optional
   filters kind, geometry, group, missing material and a row limit with total count, plus a
   `leftovers` summary counting closed paths, meshes under 5 mm, flat fragments, degenerate
   extrusions and empty containers. Reach it from `z3l query <scene> nodes` and the MCP `query`
   tool from the same `Session::read` answer, bounded so a large scene does not fill a model's
   context with every row.
  Done: Tests on a fixture holding a real mesh, a path, a micro triangle, a flat sheet, a
   degenerate extrusion and an empty container: `nodes` reports each geometry kind with its
   counts and bounds, the material filter finds missing assignments, `leftovers` counts exactly
   the garbage classes, an unknown filter key is a sentence, the MCP answer equals the CLI
   answer, a large scene is bounded by the limit, and nothing is written; `cargo xtask ci` is
   green.
  `files: app/src/cli/query.rs,crates/engine/src/read.rs,crates/engine/src/session.rs,crates/model/src/project/query.rs,crates/mcp/src/tools.rs` — `f312664`

- `[x]` **K31** a fixing arrives as the joint and the drilling it is, never as two 3.5 mm bodies
  Why: Measured on 81_1.k3, 2026-12-13: 1 303 units are fasteners (kind 69/70/71) and 70
   hinges, each a group holding a drilling segment and one or two instances whose bodies are
   symbols of 0,75…3,5 mm — 2 128 of the 2 344 bodies the import creates are under 70 mm on
   every side, and about 180 prototypes are a single degenerate triangle of a few microns. In
   our document a fastener is not a body: it is a Connection (K13) — a catalogue record and a
   line that derives the bores and one row of the order — so a K3 fixing should arrive as that,
   with its drilling, and its symbol should not become an object.
  Shape: A fixing unit becomes the joint it is: the record its unit names (or the placeholder
   the class table gives), the drilling its segment states (K30), and no mesh for the symbol; a
   prototype whose surface has no area is counted in Skipped and named in the log instead of
   becoming an object. The nesting the file states is kept where a fixing holds several parts,
   and a fitting the workshop buys is named rather than invented.
  Done: A K3 kitchen's fasteners arrive as joints with their bores and no symbol bodies: the
   count of imported objects falls by the symbols, 81_1.k3 still imports whole, the panels it
   crosses carry the holes, a degenerate prototype is counted and named, and cargo xtask ci is
   green with a test for each of the three.
  `files: crates/import/src/k3/plan.rs,crates/import/src/plan.rs,app/src/document.rs,docs/domain/k3-file.md` — `6054107`

- `[x]` **U171** The built-in assistant follows the embedded scene cleanup and visual check skills
  Why: The two workflow skills created during U170 live only in the repository; the built-in
   assistant reads its system message and tool registry, not repository files, so it cannot
   follow them.
  Shape: crates/mcp gains a skills module that embeds the repository skill files with
   include_str! and exposes their name, description and text; openai::system_message appends a
   section stating when each applies and includes the whole skill body; the skill files stay
   the one source so editing a skill updates the next build. No new dependency and no second
   copy of the text.
  Done: Tests prove the system message sent to an OpenAI-compatible endpoint contains both
   embedded skill names, their workflow instructions and the command/recipe guidance; a build
   after editing a skill carries the edit because include_str! reads the repository file; cargo
   xtask ci is green.
  `files: crates/mcp/src/openai.rs,crates/mcp/src/lib.rs,.pi/skills/scene-clean-materialize/SKILL.md,.pi/skills/visual-render-check/SKILL.md` — `78c5764`

- `[x]` **U170** Standard render material library: built-in set, procedural roughness, external libraries
  Why: The render has one workshop-only library and no standard materials; the owner asked for
   a built-in standard material set (metals, glass, wood, plastic, laminate, paints, wallpaper,
   ceiling), procedural roughness, and connectable external material libraries.
  Shape: crates/materials gains a Catalog merging the embedded standard library
   (assets/standard/library.json with PNG textures included with include_bytes), the workspace
   library.json on ids 1.., and connected external folders listed in libraries.json with a
   reserved id base; Store reads and writes the connections file and a PictureSource trait
   serves pictures from any source; Base gains a procedural RoughnessNoise channel (pattern,
   strength, scale in micrometres) on wire schema 3, mapped to scene::Surface and packed into
   the existing GpuFace spare channels; final shader evaluates value-noise roughness variation
   in material_of; preview and scene_build carry it; the material window groups records by
   library, locks read-only libraries, copies a record to the workspace, connects/disconnects
   external library folders; watcher revision covers workspace, connections and external
   folders. Not in scope: JPEG decoders, editing an embedded library in place, a full asset
   browser.
  Done: Tests prove the built-in standard library validates with all requested groups (metals,
   glass incl. RAL tints, wood, plastic, laminate, paints, wallpaper, matte ceiling), every
   standard record carries procedural roughness, Catalog merges standard/workspace/external
   with stable id bases and refuses a collision, connections round-trip and external pictures
   decode through the catalog, rough-noise channel round-trips through library.json and reaches
   GpuFace, and the material window shows the standard library read-only and can duplicate a
   record into the workspace; eye check: the material window 3D preview of a standard metal and
   of oak shows the procedural variation and their embedded textures; cargo xtask ci green.
  `files: crates/materials/Cargo.toml,crates/materials/src/lib.rs,crates/materials/src/material.rs,crates/materials/src/wire.rs,crates/materials/src/store.rs,crates/scene/src/lib.rs,crates/final/src/gpu/shader.wgsl,crates/ui/src/material_window.rs,app/src/materials_watch.rs,app/src/scene_build.rs,app/src/main.rs` — `269eb93`

- `[x]` **U169** the material window is audited with a 3D preview and the full engine-processed material channels
  Why: The material window was a flat swatch with whole-millimetre coverage and no normal map
   or bump, and the Render menu had no Materials row.
  Shape: The Render menu opens the material window; the window edits the full record with a 3D
   tracer preview, tile width and height, offset, projection, turn, specular, emission, sheen,
   bump, normal map and coat tint; the materials crate is schema 2 and the final renderer
   processes every channel.
  Done: Tests: fractional tile and coat IOR survive the fields; the preview traces a picture;
   emission and normal map change the picture; Render > Materials opens the window; cargo xtask
   ci is green.
  `files: crates/ui/src/material_window.rs,app/src/material_preview.rs,crates/materials/src/material.rs,crates/final/src/bsdf.rs,crates/final/src/gpu/shader.wgsl,app/src/render_menu.rs` — `053ea94`

- `[x]` **U168** the render camera zoom narrows the lens instead of stopping at the orbit target
  Why: The owner scrolled the wheel in Camera mode and the zoom stopped: the render free camera
   dollied toward the authored camera's fixed placeholder target a metre ahead, so the eye
   reached the target after about 2.4x of zoom and the objects beyond stopped growing.
  Shape: The render place's wheel zoom narrows or widens the free camera's projection
   (perspective field of view or orthographic height) instead of moving the eye toward the
   orbit target; the eye and target stay put, and the viewport's own distance-clamped zoom is
   untouched.
  Done: Camera-mode wheel zoom keeps shrinking the view past the old saturation, the render
   zoom test measures a hundredfold change with the eye and target unchanged, the picture
   viewer still passes 4096x, and cargo xtask ci is green.
  `files: crates/scene/src/camera.rs,crates/scene/src/lib.rs` — `244192d`

- `[x]` **U167** the render place is a picture viewer with a camera mode, ready sizes and scene cameras
  Why: The owner audited the render place: the right rail clipped its buttons, Render sat in
   the window cluster, orbiting the picture was the default and re-rendered without feedback, a
   scene could not choose its camera, the render had only two sizes, a camera had no frame size
   of its own, and wheel zoom stopped at a hard ceiling.
  Shape: Render moves into a Render menu beside File and F12; the place becomes a picture
   viewer with Fit/1:1 and a separate Camera mode carrying a denoised draft preview; the rail
   becomes clipped cards with one primary action; the camera selector lists every scene camera
   by id without changing the document; nine size presets cover screens and 300 dpi plates; a
   camera stores a validated pixel frame edited on its card, reset from the render place;
   picture zoom reaches 4096x and render zoom dollies to 10 micrometres.
  Done: The rail never draws past the narrowest window, the Render menu and F12 open and start
   a render, View mode pans and zooms without redrawing, Camera mode previews a draft and
   redraws on release, the camera selector and size presets work, CameraSize is schema 50 with
   camera.size.set and the camera card, and cargo xtask ci is green.
  `files: crates/ui/src/render_page.rs,app/src/render_place.rs,app/src/render_menu.rs,app/src/main.rs,app/src/header.rs,crates/ui/src/camera_card.rs,crates/model/src/camera.rs,crates/engine/src/scene_cmds.rs,crates/scene/src/camera.rs` — `c96a13e`

- `[x]` **U166** the reflection keeps its edge and the print plate takes 512 samples
  Why: Compared with Blender Cycles, the owner saw Z3L's sphere highlights as blurry like a
   small picture stretched: the filter averaged a reflected softbox into glass because its
   stops looked at albedo, normal and distance but not at the signal, and Print A4 was only 256
   samples.
  Shape: The filter adds a relative luminance stop beside the three guides so a reflection
   keeps its edge while ordinary noise is still smoothed, and Print A4 takes 512 samples now
   that retirement makes the extra samples cheap.
  Done: A bright square on a noisy flat field keeps its brightness and edge through the filter;
   Print A4 is 2480x3508 at 512 samples; the comparison with Blender keeps the highlight crisp;
   cargo xtask ci is green.
  `files: crates/final/src/denoise.rs,crates/ui/src/render_page.rs` — `220c750`

- `[x]` **U165** smooth curved primitives and a sharper filter
  Why: The saved A4 still life was poor: the glass and brass balls were faceted into blocky
   patches because curved primitives were flat-shaded and the tracer ignored mesh normals, the
   three-level filter smeared reflections, and caustic fireflies survived; a run was slow in
   submissions per band.
  Shape: Curved primitives carry crease-aware smooth normals, the tracer interpolates
   per-corner normals, the filter runs two levels with a median firefly guard, and a sample
   dispatches every band in one submit with retirement decoupled from the blend.
  Done: Spheres render smoothly in the viewport and the final image, cones keep a sharp rim,
   the filter no longer leaves blocky reflections or isolated specks, and cargo xtask ci is
   green.
  `files: crates/mesh/src/lib.rs,crates/final/src/soup.rs,crates/final/src/gpu,app/src/render_place.rs` — `cc7f66e`

- `[x]` **U164** a draft matches the window and the picture is never stretched
  Why: The owner reported the render place picture as a small resolution stretched over a big
   size: the draft asked for a fixed size while the room can be larger, the page enlarged the
   texture past its own pixels, and raw checkpoints flashed over a finished picture during a
   redraw.
  Shape: A draft follows the picture room's physical size until a size is typed or Print is
   chosen; the page never draws the picture larger than one point per pixel; a finished picture
   stays while a turned camera re-renders and raw checkpoints are dropped.
  Done: A draft takes the room's pixels at any scale within the tracer bounds, a small picture
   is never enlarged, a typed size or Print stops following, and an in-flight redraw keeps the
   finished picture; cargo xtask ci is green.
  `files: crates/ui/src/render_page.rs,app/src/render_place.rs` — `e6b2125`

- `[x]` **U163** the render picture turns the render's own camera
  Why: A render could only be taken from the document's camera; choosing the angle meant going
   back to the viewport first.
  Shape: The painted picture is the handle of the place's own free camera: drag orbits, right
   or Shift-drag pans, wheel zooms, Reset returns to the scene's camera; a settled gesture
   redraws the picture and never writes the document.
  Done: A headless drag over the picture asks for an orbit and its release settles; a settled
   gesture detaches a free camera, asks for a redraw when a picture exists, and reset returns
   to the document camera; cargo xtask ci is green.
  `files: app/src/render_place.rs,crates/ui/src/render_page.rs,app/src/main.rs` — `59b12e8`

- `[x]` **U162** a light's symbol follows the hand
  Why: A window's pane and outline did not move under a drag because the light's id never
   travelled with the preview drawables, and a rectangle had no direction arrow, so its turn
   could not be read while the hand was on the ring.
  Shape: light_ids_under names the light nodes at or below a node, Target::drawables hands them
   to the preview, and a rectangular light wears the same dashed direction arrow as a sun.
  Done: Dragging or turning a window moves its pane and outline on the same frame; a rectangle
   shows its emitting normal; the app tests pass.
  `files: app/src/gizmo_math.rs,app/src/scene_gizmo.rs,crates/model/src/project/query.rs` — `29b879f`

- `[x]` **U161** render belongs to the scene, its lights are calibrated and a window is one-sided
  Why: The render was a window-global tab that rendered whichever scene was active, so a person
   could not tell which tab it belonged to and a document switch showed the previous plate; the
   lights were uncalibrated, a window was dark from behind, and a four-sample draft was
   filtered whole into a soft picture.
  Shape: Render is a mode of the scene's tab with its own place per document; the rail puts
   Render first, presets choose numbers only, Cancel stands under the picture, exposure is a
   multiplier, atmosphere presets and a denoise switch are added; one exposure calibrates watts
   in both shaders, a rectangle is transparent from behind, drafts take 32 samples and previews
   reach 2048 pixels; a studio still life recipe carries the test scene and its library.
  Done: cargo xtask ci is green; a render of the still life is one lit picture with a key, a
   fill and a rim; a window seen from behind passes the scene through in both doors; every
   document keeps its own render place.
  `files: app/src/header.rs,app/src/document.rs,crates/ui/src/render_page.rs,crates/final` — `afbcefa`

- `[x]` **U147** a fastener line is one row and a parameter card, and the section adds with a plus
  Why: The owner, 2026-12-11: the fastener section offers a menu with one item, "add a fastener
   line", which reads badly and cannot grow; and the inline editor (record, span mode, end,
   inset, run) is already too wide for the card and will grow. The rule for the panel card is
   short information plus a button that opens the parameter card, and the fastener line is the
   second consumer of the operation window U146 builds.
  Shape: The fastener section stops being an inline editor. In the main card a line is one row:
   the end it runs along, a button carrying the fastener record's name, and a delete button; no
   numbers and no combos. The name button opens the fastener's parameter card (the window host
   U146 builds) with the record, the end, the span mode, the inset and the run or clearance;
   confirm writes the same `machining.set` the row writes today, one undo entry, Escape
   cancels. A `+` button in the section header opens the same card blank and appends a line on
   confirm; the single-item "add a fastener line" menu goes. The card's fields are the ones
   `fasten::show` draws now, moved into the window; the row keeps the diagnostics bound to the
   line. No command and no document field changes; the row's delete stays the record removal.
  Done: A headless test shows a bolted panel: the section draws one row per line with the end,
   the record's name and the delete, and no inset or run fields; pressing the name opens the
   card with the line's four values; pressing `+` opens a blank card and confirm appends a
   line; the delete removes it; each is one undo entry; Escape closes a card without a write;
   the card is chrome; the section no longer draws an add menu with one item; the shot is
   looked at in both themes; cargo xtask ci is green.
  `files: crates/ui/src,crates/ui/src/machining/fasten.rs,crates/ui/src/machining/mod.rs,crates/ui/src/panel_card.rs,app/src/main.rs,xtask/src/ui_rules.rs,crates/text/src/messages.rs` — `c7151f8`

- `[x]` **U141** the material is chosen in a browser window, not a combo box
  Why: The owner, 2026-12-11: the panel's material is a combo box and must be a button that
   opens a modal picker, because a material or a fitting is later chosen by group and by
   filter, not from one long list.
  Shape: One module in ui owns a picker window: an area on Order::Middle over the scene,
   declared to Chrome and to one HOST_OWNERS row, with the catalogue's families on the left, a
   search field and a preview on the right, and the rows the directory already holds (boards,
   items, edge bands) and nothing invented. The panel's material row becomes a button naming
   the current record, and choosing a row dispatches the same panel.material.set as today;
   hardware and edge banding reach the same surface later. MaterialWindow (the render library)
   is not reused: it edits records, this one chooses one. A search and a family filter ship in
   the first version, because the future list is the reason for the window. An ADR and an
   inventory row for the capability land with it.
  Done: A headless test opens the panel card, presses the material button, sees the picker,
   filters it and picks a record; the document holds the new material and the card names it;
   Escape closes without a write; the window is chrome, so a click on it picks nothing in the
   scene; an offscreen shot is looked at in both themes; cargo xtask ci is green.
  `files: app/src/main.rs,app/src/side_panels.rs,crates/ui/src,xtask/src/ui_rules.rs,crates/ui/src/inventory.rs,docs/decisions` — `e41839a`

- `[x]` **U140** a panel end is named in the product's words, per panel type
  Why: The owner, 2026-12-11: the end-trim section and the naming of the ends in general are
   wrong — on a post the bottom trim is physically the rear and the right trim is physically
   the top — and the same words are used by the band picker and the corner rows. The owner then
   fixed the direction of the count: a shelf is read from above counter-clockwise from the
   rear, a post from the left clockwise, a wall frontally counter-clockwise, and the words
   follow the product frame and not the panel's local axes.
  Shape: The owner, 2026-12-11, asks whether the ends should keep their numbers rather than
   carry physical names, because a panel that is not a rectangle has more than four ends and
   only numbers can name them. The decision is numbers for every panel, one name for the four
   ends of a rectangle as the field's hover: edge 1 rear, 2 left, 3 front, 4 right for a shelf;
   1 rear, 2 top, 3 front, 4 bottom for a post; 1 right, 2 top, 3 left, 4 bottom for a wall.
   The labels are the stable ids the document already uses, so a contour segment needs nothing
   invented; the hover carries the word a maker knows. The mapping is one table in
   model::panel_type (RectEdge to a Message) read by the trim rows, the band picker and the
   corner rows. U139 lands first: a panel's type is document data there, and the class code is
   only the fallback.
  Done: A headless test draws the four trim rows and reads the numbers 1 to 4 for a shelf, a
   post and a wall; each row's hover carries the owner's word (a post's edge 1 rear and edge 2
   top, which is the report); a contour panel's segment rows print their ids and no name; the
   band picker and the corner rows print the same labels; cargo xtask ci is green.
  `files: crates/model/src/panel_type.rs,crates/model/src/panel/geometry.rs,crates/ui/src/panel_card.rs,crates/text/src/messages.rs,crates/model/src/class.rs` — `2d0b473`

- `[x]` **U139** a panel's angles are read against its type, so a post is born at zero
  Why: The owner, 2026-12-11: a post is created with Y = -90 although every panel type should
   read 0/0/0 at birth. The owner's second answer closes the reading: a panel is not a shelf
   turned into a post — each type is built in its own plane, so the placement of a fresh part
   stays identity and the angles are zero because nothing was turned. The document must say
   which type a board is, rather than carrying the turn in a quaternion.
  Shape: The owner's decision, 2026-12-11: a panel is built in its own plane, not a shelf
   turned by a quaternion. The panel gains its type as document data (kind: PanelType), the
   placement of a fresh part is identity for every type, and the type's stance is composed
   where the panel-local frame becomes the product frame: the mesh and param evaluation, the
   picking box, the bounds, the export and the render. Every machining coordinate, vertex and
   edge id stays panel-local; only the frame between the part and the product comes from the
   type. The creation paths (typed create, fill, points) stop writing the stance into the
   placement. A schema bump follows: before 1.0 the old loader is deleted and old scene files
   stop opening (ADR 0096), and the changelog names that line. The inspector then reads 0/0/0
   for a fresh post because the placement is identity. The display-only alternative (angles
   read relative to the stance, document untouched) is rejected by the owner.
  Done: A shelf, a post and a wall created through each creation path (typed create, fill,
   points) have an identity placement and read 0/0/0; the same board's world vertices, bounds,
   machining and order-package rows are unchanged from the version that carried the turn in the
   placement; a box picked in the viewport is the board; an old scene file is refused with the
   schema sentence and the changelog carries that line; a test compares the world geometry of a
   type built both ways; typing 90 in Y writes the placement quaternion directly and undo
   restores it; cargo xtask ci is green.
  `files: crates/model/src/panel_type.rs,crates/model/src/panel/mod.rs,crates/model/src/project/wire.rs,crates/model/src/project/panel_cmds.rs,crates/model/src/class.rs,crates/engine/src/panel_cmds/panel.rs,crates/param/src/lib.rs,crates/ui/src/placement_card.rs,app/src/frame_tests.rs,docs/decisions` — `0c9a408`

- `[x]` **U160** a tool whose steps are its card says in the bar what the card asks for and what it refused
  Why: U133 gave every tool of the viewport one sentence per step, read from its own draft. The
   tools whose steps are their card are still silent: a boolean armed on a body says nothing in
   the bar while it waits for its second operand, and a pick it refuses lands nowhere a glance
   reads.
  Shape: The shape U133 landed, over the tools whose steps are rows instead of clicks: the arm
   answers its own sentence and the bar prints it beside the card, and the refusal of the last
   pick is the arm's own Message. The boolean arm is the first — bodies and rings, the two
   operand kinds the same gesture shares — and the joint's card the second, whose own rows
   already name what they edit.
  Done: A frame test arms the boolean on a body, picks a second operand and asserts the bar's
   sentence in the language of the interface, then cancels it and asserts the idle sentence; a
   refused pick prints its reason where the step was; and the hint of each such arm is a
   Message, so a missing one fails the gate rather than printing an empty bar. cargo xtask ci
   is green.
  `files: crates/ui/src/editor/boolean.rs,app/src/status_bar.rs,crates/text/src/messages.rs` — `39ac173`

- `[x]` **U142** the interface calls the pivot what the shop calls it
  Why: The owner, 2026-12-11: the word пивот is not understood by a Russian-speaking maker and
   must be replaced by a plain Russian term wherever it is still a real control. The owner also
   questioned the concept itself: for a panel it is not a pivot but the origin, and U136
   already removed that card, so the remaining term belongs to the authored manipulation point
   of a container, an object, a camera and a light.
  Shape: The owner, 2026-12-11, asked whether the program has a pivot at all: a panel does not
   — its pivot is derived from the base corner and zero, and U136 stopped drawing that card, so
   the word must not appear beside a panel's angles. A real authored pivot exists only for a
   container, an object, a camera and a light: a manipulation point the maker places, separate
   from the origin. That card keeps the concept and gets one plain Russian term in every
   message; the owner still picks it from точка вращения, центр вращения or ось вращения, and
   the default is точка вращения. The English side keeps Pivot, the ADRs keep the internal
   word, and the guide says what the point is for. Only the message table and the guide change.
  Done: No user-facing Russian message carries пивот; a test over Message::ALL proves the table
   holds the chosen term and not the old word; the pivot card, the rotate hover, the node menu
   and the guide all read the term; cargo xtask ci is green.
  `files: crates/text/src/messages.rs,crates/ui/src/pivot_card.rs,docs/domain` — `1c55c9b`

- `[x]` **U138** a number field is a calculator
  Why: The owner, 2026-12-11: every numeric field in every card must be a calculator — any
   computable expression typed into it is evaluated — because a maker adds a gap to a board or
   halves a span without leaving the field.
  Shape: Scrub::parse is the one place a typed string becomes a number, so the evaluator lives
   beside it: a small recursive-descent arithmetic parser (integers, decimals, + - * /,
   parentheses, unary minus) that answers f64, and a division by zero or an overflow a readable
   refusal in both languages. Every field passes its unit parser through the same evaluator, so
   millimetres, degrees, counts and angles all accept an expression; the shared field, the tool
   card and the inspector gain it without a private copy. No dependency: the grammar is a few
   dozen lines. After Enter the field shows the evaluated number and the unit stays outside the
   box.
  Done: Typing 1000/2-18 into an X field writes 482 mm; (12+8)*2 into a trim field writes 40;
   3/0 and 2+ are refused with a sentence and write nothing; the parser is tested on
   precedence, parentheses, unary minus and a hostile 1e308*10; the shared field, a tool card
   field and a placement field each take an expression in a headless test; cargo xtask ci is
   green.
  `files: crates/ui/src/scrub.rs,crates/text/src/messages.rs,app/src/frame_tests.rs` — `6ac5410`

- `[x]` **K30** a K3 segment that states drilling parameters becomes a hole, not a guide
  Why: Measured on 81_1.k3, 2026-12-13: 3 107 lines arrive as guide paths named Part N, and 3
   036 of them sit inside a fastener, a hinge, a hanger or a rail unit — they are the drilling
   segments the file authors its holes with (docs/domain/k3-file.md › Drilling as K3 authors
   it). The parameters are in the file and unread: the FixHole chunk holds nine strings of the
   documented shape ("0,0,13,35,0", "12,2,0,0,713", …) beside FixSide (14) and FixHz, so the
   kitchen's holes do not reach the scene at all and the tree is full of paths.
  Shape: Decode FixHole/FixSide/FixHz and give a planned node the drilling it states: a segment
   whose parameters name a bore becomes PlannedKind::Drilling (the one I4 landed for Basis)
   with its two diameters and depths and the hole's own axis, and a segment with none stays a
   guide. What the parameters cannot prove stays counted and named rather than guessed, and the
   nine strings of this file are written down in the note.
  Done: The fixing segments of 81_1.k3 import as drilling lines whose bores match the FixHole
   strings, the panels they cross derive the holes, the lines that state no parameters stay
   guides, the count of paths in the tree drops by the segments that became holes, and cargo
   xtask ci is green with a fixture test for both kinds.
  `files: crates/import/src/k3/scene.rs,crates/import/src/plan.rs,app/src/document.rs,docs/domain/k3-file.md` — `369e7f3`

- `[x]` **K23** a board name is exact when two parts of its product share one band count
  Why: Measured in K20 (`plan/notes/K20.md`): a board is now named by its product block of the
   element list, and every board of both originals takes a part name (162 of 162 in `3.k3`, 155
   of 155 in `72.k3`, none wearing a fixing name). What stays inexact is one tie: two parts of
   one product with the same number of banded edges are told apart only by the shop stored
   order, so 5 of 36 «Стойка» land on code-12 boards and 3 «Полка» on code-11. The list states
   no per-node index and no box past element 951, and the unit header counter is ruled out (46
   of 162 against the list order).
  Shape: Decide the tie by the fact the file does not carry yet: K3 TElems rows (UnitPos,
   ParentPos, CommonPos, ElemName, X/Y/Z) prove which unit an element belongs to, and then a
   board binds by its own position instead of by its band count. Without them, look for a
   stored field that reproduces the block order (each part prototype id is the candidate K20
   left). Keep the band-count block as the fallback, and keep the count of boards the list
   names nothing for in the import notice.
  Done: Importing the owner 3.k3 and 72.k3, every «Стойка» lands on a code-11 board (36 and 32+
   boards) and every «Полка» on code-12, a board bound from the element table is never bound by
   a size match, the tie and its source are written in docs/domain/k3-file.md, a test proves
   the tie rule on the rows or on a fixture, and cargo xtask ci is green.
  `files: crates/import/src/k3/element.rs,crates/import/src/k3/plan.rs,docs/domain/k3-file.md` — `7b08141`

- `[x]` **K22** selecting and dragging one part of the imported kitchen does not stall
  Why: The owner's report, 2026-12-10: in the imported 72 scene, selecting a стойка to move it
   makes the program hang for a moment, and dragging the arrow stutters. Not measured yet, and
   the three suspects are all in the way from a click to a frame: the drag opens a guarded
   edit, so every dispatched placement copies the whole document (3 ms at 7 868 nodes), the
   move rule and the resting guard measure obstacles against the whole scene per pointer move,
   and a preview re-uploads every drawable's world vertices. Each of them is already a known
   cost in docs/performance.md; what is missing is the number for this gesture.
  Shape: Measure first, on the owner's 72.z3l: the time from the click to the gizmo appearing,
   one frame of a drag and the dispatch inside it, and which of the three is the second. Then
   take the biggest: a planned-style edit for a drag that is its own transaction, a move rule
   that reads an index instead of walking the scene, or a preview that uploads one drawable.
   The numbers go into docs/performance.md.
  Done: Selecting a part of the imported 72.z3l and dragging its arrow holds the frame budget:
   the click answers in under 100 ms and a drag frame costs what a still frame costs, measured
   in docs/performance.md and asserted by a probe; cargo xtask ci is green.
  `files: app/src/translate_gizmo.rs,app/src/document.rs,crates/model/src/project/move_query.rs,crates/model/src/project,crates/engine` — `c3701d4`

- `[x]` **K21** a band keeps the thickness the file states, and a missing record is made rather than guessed
  Why: The owner's report, 2026-12-10: the project states an edge band of 0.45 or 0.5 mm and
   the import put 2 mm on it, in a base that certainly holds a 0.5 band. Measured: the file
   lists a band as its own element — ElemName[63] and ElemName[1131] are «Кромка» — with its
   own numbers in the parallel XUnit, YUnit and ZUnit arrays, while Document::band_record picks
   a catalogue record by the board it covers and takes that record's thickness (2 mm), which is
   a guess and not the file's number.
  Shape: Wear the band the file states: read the strip's own size out of the element list at
   its index and set the banding from those numbers, and let the catalogue record only name the
   material. When no record carries that thickness, make a temporary record of the file's
   numbers rather than substituting another — a band of 0.45 is a band of 0.45, and the card
   and the order package both read it. A band the file does not size keeps the current
   nearest-record rule with a sentence.
  Done: The 0.45/0.5 mm bands of 72.k3 and 3.k3 arrive as 0.45/0.5 mm and the panel's edges
   report the file's thickness; a test asserts one band's thickness and width against the
   file's numbers; a board whose file states no size still gets the nearest record with the
   sentence K11 wrote; no record is invented silently and a temporary one is named as such on
   the card; cargo xtask ci is green.
  `files: crates/import/src/k3/board.rs,crates/import/src/k3/plan.rs,crates/catalog/src,docs/domain/nomenclature.md` — `b386179`

- `[x]` **K17** K17 a K3 product document imports the boards it carries and names the rest
  Why: The owner's report, 2026-12-10: 110.k3 (7.4.2295, 1 436 886 B) does not import.
   Measured: section 6 holds 34 block-shaped records at 41 436, 45 117 and 173 449 inside and
   after the attribute chunks, and a tree at 1 290 311 with one root and 143 leaves whose ids
   run 0..142 — so the file is one product whose prototypes are the catalogue's records, 34 of
   which carry a mesh and the rest state none. This build reads neither: its pool locator
   refuses a geometry chain that no page header or parameter record announces, and a leaf whose
   prototype has no block is a refusal rather than a counted part.
  Shape: Read the prototype table these files carry (the ProtoInfo records, one per prototype,
   143 of them), take the chain of blocks wherever it starts — a page header is a convenience
   and not a promise — and map the blocks to the records they belong to. A leaf of a record
   with no mesh is counted and reported like the machining, not refused; a leaf of a record
   with one is a body. The numbers are written into docs/domain/k3-file.md §Versions.
  Done: 110.k3 imports its boards as panels and the parts whose records carry a mesh as bodies,
   with the rest counted in Skipped and named in the log; 1517.k3, the other product document,
   is refused with a sentence that says it carries no geometry; the 7.6 fixtures, 1-74.k3 and
   72.k3 read as they do today; cargo xtask ci is green.
  `files: crates/import/src/k3,docs/domain/k3-file.md` — `89ca4a2`

- `[x]` **K29** a node is named the way the file named it, from the tables the file carries
  Why: The owner's report, 2026-12-13, on 81_1.k3: «Почему в сцене есть Part ... без названий
   взятых из данных к3? По-любому в исходнике есть атрибуты какие-то». Measured on that file:
   the import names 12 of 2 382 bodies and 88 of 127 panels, because the only naming rule is a
   size match against ElemName's 2 230 entries, each consumed once. The file carries the
   binding: ElemName (2 230) with DetailPos/CommonPos, UnitName (22: «Варочная поверхность
   bo_210rc…», «Стул кухонный») with UnitPos (2 934) and ParentPos (1 549), beside
   TopParentPos, LevelPos, UnitCode and Article. The prototype table is not one of them:
   $ProtoInfo holds the shop's nine layers (Shkaf.ptl) and their id/value pairs, so a
   prototype's own name is not a field this build can take (plan/notes/K29.md).
  Shape: Decode the position arrays and bind a name to a node through them: ElemName[i] names
   the element whose positions are DetailPos/CommonPos at i, UnitName[j] names the unit whose
   positions are UnitPos/ ParentPos at j, and a node of the stream is found by its own
   position. The plan's node takes the name that binding gives it and keeps the size match only
   as the fallback it is today, with the reader still counting what it cannot name. $ProtoInfo
   is a layer table and is not read for names. The framing of each array and the proof of the
   alignment go to docs/domain/k3-file.md and plan/notes/K29.md.
  Done: A node the file names arrives with that name, not Part 12: the units of 81_1.k3 wear
   their UnitName («Стул кухонный», «Варочная поверхность…»), a panel keeps the part name the
   element list gives it, and the number the log reports as unnamed falls from 2 370 bodies to
   the parts the file truly does not name; the fixtures keep their own counts; cargo xtask ci
   is green.
  `files: crates/import/src/k3/container.rs,crates/import/src/k3/scene.rs,crates/import/src/k3/element.rs,app/src/document.rs` — `fc1859f`

- `[x]` **O42** a shop's hardware set becomes catalogue records joined by their article
  Why: The whole of the entry I7 as it was written, which the owner's ruling of 2026-12-14
   moved here: a shop brings its own library — a folder tree of models, an XML nomenclature
   base and sometimes a `.config` descriptor, measured in I1 — and the join between a record
   and a model is the article inside the document (`Header.Article.Code`, a `Name` or `Mat`
   after `\r`), never the file name, which carries the article in 98 of 6 811 files. Measured
   for it: 3 927 rows in 7 bases, 2 096 of 2 098 document articles joined, two documents
   matching no row, 1 762 base rows no document names, six spellings of a unit, a `Group_Name`
   path of 0–5 segments, 34 rows with no article, and no row stating a currency.
   `crates/catalog` has records, overlays and the package envelope, but no `create_package`, so
   the package the import authors is part of the work.
  Shape: Read a folder and its XML base into records (article, name, `Group_Name` as the
   catalogue path, unit, price, thickness, colour, `NoAvailable`), each `.fr3d` or `.f3d` as
   the record's part document and its thumbnail as the picture, joined by the article; one
   overlay per batch, one undo entry; a record without an article is reported; a `.config`
   descriptor's numbers stay in the file's table until the hinge rule (O32) decides where they
   live. No paid sample enters the tree: the test builds a small XML base and a small document
   in memory. What a record may point at — a part document that is not our scene file — and
   where the picture lives (O25) are the two shapes the earlier session could not settle alone;
   its options and their costs are in `plan/notes/I7.md`.
  Done: A synthetic set of two records and one document joins by article into one overlay; a
   record with no article and a document with no matching record are each reported by name; the
   import is one undo entry; `cargo xtask ci` is green.
  `files: crates/catalog/src/import.rs,crates/catalog/src/catalogue.rs,crates/catalog/src/overlay.rs,crates/catalog/src/write.rs,docs/research/fr3d` — `2e9677b`

- `[x]` **O41** the catalogue card attaches a record's model: choose the file, copy it into the package and write its path and hash
  Why: The owner's request, 2026-12-09: «редактировать: выбрать файл модели в карточке и
   записать path + посчитать hash. Каталог же руками будет наполняться.» The record's part is
   the only link between a catalogue record and the model it places (PartRef = a relative path
   inside the package plus the hash of that file, ADR 0149), and it exists in the file — but
   the catalogue card edits only the kind's property rows, so a workshop filling its catalogue
   by hand cannot attach a model to a fastener, a hinge or a runner at all: every part today is
   generated by a script or imported, never chosen. A record without a part is a fastener row
   that places no line and draws no body (U134, U135).
  Shape: The card grows a Model section: the record's current part (its path, and whether the
   file is linked, gone or changed since the hash was written) and one request row «Choose a
   model file…». The card opens no dialog and asks the operating system for no path (ADR 0182):
   it only records the request, the shell runs its own picker and hands the chosen path back.
   Then the catalogue crate does the rest in one write — it reads the file through the editor
   (a file this build cannot open as a scene is refused with the sentence and nothing is
   written), computes catalog::ContentHash over the bytes, copies them into the package's
   parts/ folder under a free relative name, and writes the record's part with one manifest
   bump: an identical file already in the package is reused by its hash, an existing different
   file is never overwritten because another record may name it, and a path that is not a plain
   ASCII relative name is refused as PartPath already refuses it. The box is not measured here
   (PartRef stores None): the resolver measures the document when it reads it. A record's model
   is one write like a price row — the card's save semantics do not change.
  Done: A test chooses a scene from outside the package and asserts the file is copied into the
   package's parts/, the record stores the relative path and the hash of the written bytes, the
   candidate catalogue validates and one revision moves; choosing a file this build cannot read
   is refused with the sentence and writes nothing; choosing the same bytes twice reuses the
   one copy; and a fake card request reaches the shell, which owns the dialog. cargo xtask ci
   is green.
  `files: crates/catalog/src/write.rs,crates/catalog/src/part.rs,crates/ui/src/catalogue.rs,app/src/catalogue_app.rs,app/src/file_picker.rs` — `31bd8f5`

- `[x]` **O40** A bought system is one record, and its articles and prices are a variant matrix
  Why: a drawer system is sold as one article per nominal length, box height and design and
   priced per cell (owner, 2026-12-08), while the record holds one price (price.rs) and an
   overlay row is keyed by an item alone (overlay.rs), so the only way to say it today is a
   record per size — the shape the prior art's 599 assembly-unit records show the cost of
   (docs/research/k3/NOMENCLATURE_DB.md §5)
  Shape: an overlay row is keyed by the record and its axis values; a package declares axis
   rows and a kind cites them; a record lists the axes it uses and carries no article and no
   price; price, quotes and on_hand take the axes and a missing cell is a sentence naming the
   axis; the starter ships the kind and a test builds a two-axis matrix in code
  Done: a system with two axes resolves its part document at either value of each, a matrix
   answers the article, the price and the stock of one cell, a cell the matrix does not hold is
   a sentence naming the record, every axis value and the source, a record with axes that also
   carries article or price is refused at load, and a record without axes answers the same
   queries with the empty key
  `files: crates/catalog/src/overlay.rs, crates/catalog/src/wire.rs, crates/catalog/src/property.rs, crates/catalog/src/view.rs, crates/catalog/src/starter.rs, crates/catalog/src/catalogue.rs, crates/catalog/src/import.rs, crates/catalog/src/select.rs, docs/domain/nomenclature.md` — `f2566d6`

- `[x]` **O34** the directory's whole practice is studied against ours, and our model is written down beside it
  Why: The owner, 2026-11-30: before the catalogue moves again, study K3's experience as its
   wiki records it — the structure of the materials and hardware directory, which fields a
   record carries, which properties a workshop adds, which kinds of materials and hardware
   exist, and how each one is installed — build the complete picture of how it works there,
   carry it onto this project improved, and do not repeat its shortcomings. What we hold today
   is fragmentary: `plan/notes/O17.md` (the record's class, the model in the user's library,
   the phantom, the length x width x depth size, the markup and waste coefficients, the cut
   multiple), `plan/notes/O31.md` (the four placement kinds and `AccPlace`), and the hinge O32
   describes as a system of parts chosen by a rule — while the tree holds a registry of kinds,
   sets, properties, families, overlays and rule tables, and no written comparison with the
   practice a workshop keeps. Two of the owner's own rules must survive the comparison: any
   linear stock is built by the fact of its application — a rail is drawn to the niche minus
   the flange allowances, and its purchase length enters only the price and the purchase — and
   a model lives in the user's library, so a record may name none.
  Shape: One study, one written result. Read the pages a workshop's directory is made of — the
   nomenclature handbook, the chapter that adds each kind of material and each kind of
   hardware, the four placement commands, the summary specification and the order's cost — and
   record what each answers: the fields a record carries, the properties a workshop adds for
   itself, the kinds and their groups, the article and external keys, the units, the prices and
   coefficients, the model file, the placement, and the mechanisms that are selected from parts
   by a rule. Then write our model as one document beside it: what we keep, what we change and
   why, what we refuse, the questions only the owner can answer, and the tasks the comparison
   seeds. The comparison is the deliverable and not code: this task changes
   `docs/domain/nomenclature.md` and `docs/domain/classes.md` and appends its note; a change to
   a crate waits for the tasks it seeds.
  Done: `docs/domain/nomenclature.md` carries the comparison — one table with a row per fact, a
   K3 column and a Z3L column, over the record's fields, the property types, the kinds, the
   price and its coefficients, the model and its absence, the unit, the article and the
   placement — and one sentence per row that says what we keep, what we improve and what we
   refuse; `docs/domain/classes.md` names the measurement the study adds to a class, or says
   why a class carries none; `plan/notes/<ID>.md` cites every page read and holds the owner's
   open questions; the tasks the study seeds are filed with their `files:` hints; `cargo xtask
   docs`, `cargo xtask plan` and `cargo xtask ci` are green.
  `files: docs/domain/nomenclature.md,docs/domain/classes.md,plan/notes,crates/catalog/src,crates/model/src/class.rs` — `1cc462a`

- `[x]` **O17** a leg and a hanging rail are bought records with a class, so a build that names them gets them cut and priced
  Why: The wardrobe's four legs and its hanging rail are geometry bodies because no furniture
   entity is a fitting: they are drawn, they are not cut from a sheet and they are not priced,
   although the task calls them part of the piece. The class registry names them (20.06 is the
   hanging rail) and the domain says a fitting is a piece mounted on a part.
  Shape: The catalogue's starter carries the rows a workshop buys — a leg of a diameter and a
   height, a rail of a diameter and a length — with the class that makes them fittings, so a
   build names a row and gets a part in the cut list and a line in the price instead of a solid
   nobody counts. The acceptance recipe then names them the way it names a board.
  Done: The recipe's four legs and its rail appear in the parts table and in the order
   package's price rows, and the prompt no longer says the hardware is drawn simply (one
   scenario test over the recipe).
  `files: crates/catalog/src/starter.rs,docs/domain/classes.md,app/tests/recipes` — `e649061`

- `[x]` **O33** a record whose library holds no model says so before it is placed
  Why: The owner, 2026-11-29: a hardware model lives in the workshop's own library, so a record
   may carry none, and an attempt to place one is a warning that the model is missing, a
   refusal, or a phantom from the record's dimensions. The command now answers the last two
   (`on_missing_model`: `phantom` by default, `refuse` on the caller's word, O17), and nothing
   says a word to a person: the arm places a box and the frame draws it as if the record had
   been measured.
  Shape: The insertion arm reads the record's part reference and, when it is absent, says so
   before the click: one row in the tool card and one sentence in the status line, with the two
   outcomes the command already has as the choice — *place the phantom* (the record's own
   numbers) or *wait for a model* (the refusal names the record). The warning is the
   operation's feedback, so the budget, the ink and the wording follow the insertion gesture it
   belongs to; a record with a part document is silent as it is today.
  Done: Tests drive the arm: a model-less record shows the warning row and the sentence, *place
   the phantom* dispatches `catalogue.insert` with `phantom`, and *wait for a model* dispatches
   `refuse` and shows the refusal naming the record; a record with a part document draws no
   warning; the arm's state is one value and one undo entry per placement; `cargo xtask
   ui-rules` and `cargo xtask ci` are green.
  `files: crates/catalog/src/item.rs,crates/ui/src/editor/insert.rs,app/src/insert_gizmo.rs,app/src/document.rs` — `bea735c`

- `[x]` **O32** a hinge is a system assembled from parts by a rule, and every mechanism selects the same way
  Why: The owner, 2026-11-29: a hinge is not one record but a system — a cup, a mounting plate
   and a cap — chosen by facade thickness (15–24 mm, 14–32 mm, glass), overlay (full, half,
   inset), opening angle (95°, 110°, 165°) and cup mounting (screw, press-fit, clip); a
   pantograph is chosen by its minimum and maximum size; every mechanism of the workshop
   selects this way. The directory holds rule tables (ADR 0260) and a record holds one class,
   but nothing turns a build's numbers into the records one mechanism is made of, so a hinge is
   priced nowhere and a build cannot ask for one.
  Shape: A mechanism is a class whose parts are named by a rule table: the axes are the build's
   own numbers, the fields are the records and their counts, the first matching row is the
   answer, and no matching row is a refusal naming the input that found nothing. The
   articulation stays out of it — a rule table answers which parts, never how they move. A
   mechanism with one record is the same shape, so a pantograph needs no second path.
  Done: A test asserts a 16 mm carcass with an 18 mm overlay door at 110° resolves a cup, a
   plate and a cap from the fixture's rules, one row per part in the order package's fitting
   table with its price; a thickness no row covers is a refusal naming the thickness; a
   mechanism whose record carries no class is refused by name; `cargo xtask ci` is green.
  `files: crates/catalog/src/rule.rs,crates/model/src/class.rs,crates/export/src/rows.rs,docs/domain/nomenclature.md` — `bcb02ca`

- `[x]` **O31** the class says where a fitting attaches, and the insertion arm clings to that surface
  Why: The owner's rule, 2026-11-29: a support sticks and slides along a panel's face and never
   to its edge, while an inset support (подпятник) goes on the edge; a rail clings to the
   niche's side walls; a pull-out hanger sticks to a panel's underside. The class registry
   names what a thing belongs to (`host`) and nothing about the surface it attaches to, so the
   insertion arm O14 landed leaves the node under the pointer with nothing to cling to, and a
   leg can be dropped on an edge by hand.
  Shape: A trait on the class row — face, edge, niche, underside, free — read by the insertion
   arm: the preview clings to the surface the class names and slides along it, a surface the
   class does not name is refused in words, and a class naming none stays free. The doc's
   fitting table gains the column and the rows that fill it, and the row joins the class
   registry test. Per .pi/skills/design-operation: the armed state, the preview, the cancel,
   one undo entry, the cursor and the awkward cases.
  Done: Tests drive the arm: a support previews on a panel's face, slides along it and is
   refused on an edge; an inset support previews on an edge; a rail clings to the two side
   walls of a niche; a class naming no surface is placed freely; one undo entry per placement,
   and `cargo xtask ui-rules` and `cargo xtask ci` are green.
  `files: crates/model/src/class.rs,docs/domain/classes.md,crates/engine/src/catalogue_cmds.rs,crates/ui/src/editor/insert.rs,app/src/insert_gizmo.rs` — `fb25f7a`

- `[x]` **O30** a package states its own stamp, so a poll does not read a million files
  Why: The revision is a hash over every file of the folder (source.rs::revision) and the
   watcher polls it every 400 ms. One record per file is what makes a folder diffable and is
   ADR 0158 decision, but at a million records the poll reads a million stamps every poll and a
   save rewrites the whole hash. The load reads every record once and is right to; the poll
   must not.
  Shape: The writer writes the package own index file last: id, kind, name, slug, folder, unit
   and archived per record, in the reader order, so the index is a projection of the record
   files and never their replacement. The reader takes the revision from directory.json, the
   manifest, the registry and the index of each package, reads the records when a package stamp
   moves, and reads a package without an index the old way so a folder written by an older
   build still opens. An index that names a record file which is not there is a readable
   refusal naming both.
  Done: Measured and recorded in docs/performance.md: a poll over a package of a million
   records no longer reads its record files, and the load of that package is timed; a package
   written by the old writer still loads; an index naming a missing record file is a refusal
   naming both.
  `files: crates/catalog/src/source.rs,crates/catalog/src/write.rs,crates/catalog/src/wire.rs,docs/performance.md` — `1e2e1e5`

- `[x]` **O29** many records are selected and edited as one write
  Why: A workshop that imports a supplier range edits it in batches: a hundred decors take one
   price, an obsoleted series is archived together, a whole range moves into its own folder.
   The window edits one record per save (ADR 0158), so the same act is a hundred saves, a
   hundred revisions and a hundred chances to stop halfway.
  Shape: A selection in the table (click, shift-click for a range, ctrl-click to add, ctrl-A
   over the current query result), a bar above the card that names the count and offers only
   the fields every selected kind accepts, one write through FolderWriter::save_items with one
   revision, the fields the kinds disagree on drawn as untouched, and one sentence naming what
   was written. A destructive edit asks once and names what it changes; a refusal leaves the
   folder exactly as it was.
  Done: Tests in ui and catalog: a hundred records take one price and one revision, a field no
   selected kind accepts is not offered, a value one selected kind refuses writes nothing, and
   the count the bar names equals the rows it wrote.
  `files: crates/ui/src/catalogue.rs,crates/catalog/src/write.rs` — `7f6cf56`

- `[x]` **O28** a folder is authored in the window, and a record is filed by dragging it
  Why: Subfolders are registry rows a workshop writes itself, and FolderWriter writes records
   only: a folder exists today when a package file declares one, so a person cannot create a
   subfolder, rename it, or move a record into it. A tree that can only be browsed is a browser
   of somebody else folders.
  Shape: FolderWriter grows the registry write: one atomic save of the package registry.json,
   validated by the loader own rules before any file moves and with the manifest written last,
   so one write is one revision. The navigator offers create, rename, move and delete under a
   branch, and the table files the selected record into a branch by drag; deleting a folder
   that still holds children or records is refused naming them; a read-only package refuses
   with a sentence; an unfiled record stays listed under Unfiled.
  Done: Tests in catalog (a registry round-trips, a delete with a child or a record left behind
   is refused naming it, a read-only package writes nothing) and in ui (a record filed by drag,
   a new subfolder is drawn at once); cargo xtask ui-rules and cargo xtask ci are green.
  `files: crates/catalog/src/write.rs,crates/catalog/src/folder.rs,crates/ui/src/catalogue.rs` — `92f11c9`

- `[x]` **O25** a record names the picture it wears as a file in its package
  Why: Textures are open (§18.3): a decor’s picture is a file, and an absolute path would break
   a package that a workshop copies.
  Shape: `Asset { path, hash }` on a record, `assets/` in the package, reading through the
   package chain — the workshop’s own packages first, the declaring one second — with a hash
   mismatch reported as a version to accept and a path leaving the package refused.
  Done: A texture is found in the workshop’s package before the supplier’s; a changed file is a
   notice and not a silent swap; a `..` path is a load refusal.
  `files: crates/catalog/src/item.rs,crates/catalog/src/wire.rs,crates/catalog/src/source.rs` — `e807057`

- `[x]` **O24** a price and a stock count arrive from a named source, and a record may have several
  Why: One decor is bought from two or three dealers at once, and `with_overlays` refuses the
   second list while the record holds one price (ADR 0256).
  Shape: A price flavour of the overlay beside stock; `quotes(id)` and `on_hand(id, source)`;
   uniqueness narrowed to the source; the importer writing one overlay per batch; the card’s
   *Where to buy* block; the preferred source from the workspace settings.
  Done: Two overlays from different sources coexist on one record and two from one source are
   refused naming both files; a price list import writes one overlay and moves the revision
   once; the order package still reads the record’s own price.
  `files: crates/catalog/src/overlay.rs,crates/catalog/src/catalogue.rs,crates/catalog/src/import.rs,crates/ui/src/catalogue.rs` — `f6b29cc`

- `[x]` **O23** the catalogue window files records in a tree and edits the registries
  Why: The window groups items by kind and shows the registries read-only; ADR 0255 makes
   folders a second way to look and the sets, units and folders rows a workshop authors itself.
  Shape: A folder tree beside the kind grouping with a switch between them and an *Unfiled*
   branch; the card’s fields from the kind’s sets with their defaults; an editable registry
   view (kinds, sets, properties, units, folders) through `FolderWriter`; a read-only package
   marked and refused.
  Done: A record is filed, moved between folders and listed under *Unfiled*; a new kind with a
   set is authored and a record created from it starts at the defaults; a save into a read-only
   package is refused with a sentence; `cargo xtask ui-rules` is green.
  `files: crates/ui/src/catalogue.rs,app/src/catalogue_app.rs,crates/catalog/src/write.rs` — `33b7bb1`

- `[x]` **O18** a facade is assembled from a base material and a finish, so a veneer and a lacquer are two records and not a matrix of combinations
  Why: The owner's requirement, 2026-11-25: the materials a workshop names — a veneer, a
   lacquer, a patina — are each a material in its own right, and a facade is assembled from
   them rather than from a record per combination, so that 30 veneers and 5 lacquers do not
   become 150 records. ADR 0243 settles the renderer's side: a surface is a base plus one coat,
   and the coat costs no extra lobe per drawable because the frame merges the two into one
   `Surface`. What is still undecided is how the catalogue says it, and today nothing composes:
   `docs/domain/nomenclature.md` gives a record an appearance and a finish, Y8 builds the
   library that holds the channels, O16 makes a record refer to a library material, and a part
   still names one material that must already be the finished surface. It waits on Y8 and O16.
  Shape: A part names a **base** material — a library record: a veneer, a paint, a metal, a
   patina — and optionally a **finish** — a library record whose coat group is the lacquer,
   with a weight and a gloss percent (ADR 0243). The frame merges the two into one `Surface`
   before the tracer sees it: the coat is a field of the frame's surface, never a second
   drawable, so a composition costs no extra lobe and no extra record. A finish named without a
   base, a base that is itself a finish, and a finish whose record has no coat are readable
   refusals naming the record. The directory's appearance row references the two ids and stores
   no colour of its own (O16), the session resolves them like any other record, and a missing
   material stays a diagnostic rather than a substitution (ADR 0148). The rejected alternative
   is written down in the entry: one record per finished surface, with the veneer and the
   lacquer chosen together, which multiplies the library by the finish list and makes a new
   lacquer edit every veneer record.
  Done: Tests in `catalog`, `engine` and `app`: a part naming a base and a finish reaches the
   frame as one `Surface` with a coat, and a part naming a base alone reaches it with no coat;
   30 bases and 5 finishes resolve 150 combinations out of 35 records, asserted over the
   directory rather than described; a finish whose base is missing, a part naming a finish as
   its base, and a finish with no coat are refusals that name the record; the scene file stores
   the two ids and never the resolved numbers, so a library edit reaches every part that names
   it; the inspector's material diagnostics still read the resolved surface; cargo xtask ci is
   green.
  `files: crates/catalog/src,docs/domain/nomenclature.md,app/src/scene_build.rs,crates/scene/src/lib.rs,plan/notes` — `4024773`

- `[x]` **O45** a fastener names a rule the catalogue holds, and the card picks it from a list
  Why: layout-rule is PropertyType::Text in the starter, so a person types a name that nothing
   checks against a RuleTable, and a typo is a rule that yields nothing; the card can neither
   offer the rules nor refuse an unknown one. It waits on O44, which makes a rule a row.
  Shape: The fastener kinds layout-rule becomes a reference to a rule the package holds, the
   card draws a picker of the rules whose family is fastener, a value naming no rule is a load
   refusal naming both, and the order package keeps writing the rules answer as it does today.
  Done: A new fasteners card offers the rules the starter ships and refuses to save with none;
   a package naming a missing rule is a readable error at load; cargo test -p catalog -p ui is
   green.
  `files: crates/catalog/src/starter.rs,crates/catalog/src/item.rs,crates/ui/src/catalogue.rs,crates/catalog/src/rule.rs` — `18e76d3`

- `[x]` **O44** the registries are a directory of their own, and a placement rule is a row in it
  Why: Owner, 2026-12-13: the registry button prints text and does nothing, so it goes; and a
   fasteners rule is a free-text name with nothing to pick from. K3 keeps the property
   registry, its value lists and the placement rules in a directory of its own (four panes:
   properties, value list, tuple composition, tuple values), and a record names a rule by
   number; our RuleTable already holds the numbers and the chain, and no place in the window
   lists them. It waits on O27 for the tab host.
  Shape: The Registries tab becomes the properties directory named the shops way: the kinds,
   sets, properties, units and folders rows it lists today, plus every rule table of the
   package as a row with its axes and its result fields, written through FolderWriter; the mode
   switch disappears; layout-rule stays a name until O45 makes it a reference.
  Done: A rule is created and edited in the window with its axes and its result, and it
   survives a save and a reload; the records tab carries no mode switch; a read-only package
   refuses the write with a sentence; cargo xtask ui-rules is green.
  `files: crates/ui/src/catalogue.rs,app/src/catalogue_app.rs,crates/catalog/src/write.rs,crates/catalog/src/rule.rs,crates/text/src/messages.rs` — `5a3e2ee`

- `[x]` **O27** the catalogue window is tabs over a navigator, a virtualized table and a card
  Why: A million rows are navigated, not scrolled. The window today is a two-view switch over
   one flat list of names drawn widget by widget, with no column, no sort and no count: the
   person cannot tell how many rows matched, cannot order by thickness, and cannot reach a
   record except by scrolling or by typing into one filter box.
  Shape: Tabs (Library, Registries, Packages) in place of the switch, each a place that keeps
   the filter, the open folder and the sort; the navigator of the tree with a count per branch
   and the by-folder/by-kind switch; a table through egui_extras::TableBuilder with the columns
   a record actually has and a sortable header, drawn from O26 query on a worker in the shell
   that holds one answer and one pending; a filter bar (text, kind, folder, archived) and a
   count line; the card stays the third column. The window view state is its own, never a
   package (ADR 0257).
  Done: A headless test over a hundred thousand records draws only the rows inside the
   viewport, a keystroke and a sort go to the worker and leave the frame at its cost, a tab
   switch keeps the filter and the open folder, the keyboard walks the list and Enter opens the
   card, and cargo xtask ui-rules is green.
  `files: crates/ui/src/catalogue.rs,app/src/catalogue_app.rs,crates/catalog/src/catalogue.rs` — `57ddfa3`

- `[x]` **O26** the catalogue answers a query as an ordered list, and builds its index once per revision
  Why: The window walks the catalogue inside the frame: catalogue.rs::tree collects every
   record of every kind into a fresh Vec, lowercases every name for the filter and sorts the
   result, every frame; a million rows is a million allocations a frame. The crate answers
   items_of_kind and nothing paged, so no window can ask for the ten-thousandth row without
   building all of them first.
  Shape: Catalogue::new builds, once per revision, the orders the window reads: (kind, name,
   id) and (folder, name, id), plus the counts per kind and per folder including Unfiled.
   Catalogue::query takes Query { kind, folder, text, archived, sort } and answers Vec<ItemId>
   in a stable order with the match count; the text match is case-insensitive containment over
   the name, the slug, the article and the external keys. The functions are pure and
   synchronous: the thread that runs them belongs to the shell (ADR 0257).
  Done: A generated package of one million records answers a filtered query and an unfiltered
   one in the index order, measured and recorded in docs/performance.md; a query allocates only
   its answer; the counts agree with the same filter; cargo test -p catalog is green.
  `files: crates/catalog/src/catalogue.rs,crates/catalog/src/view.rs,crates/catalog/src/item.rs,docs/performance.md` — `1063d03`

- `[x]` **O43** a new record's card changes its kind and keeps the old kind's fields, and our rows stay English
  Why: Owner, 2026-12-13: choosing fastener on a new item leaves length, diameter and layout
   rule as em dashes that cannot be typed, and a Russian window prints Length, Diameter and
   Layout rule for our own starter rows. Two defects: the cards kind combo changes draft.kind
   without rebuilding draft.values, so every property the new kind accepts is absent from the
   draft and the row draws a dash; and the cards rows draw row.label() instead of
   property_label, which the registry view already uses.
  Shape: The kind change rebuilds the draft values from the new kinds accepts(), keeping the
   value of a code both kinds carry; the card labels go through property_label; messages.rs
   gains the starter slugs it lacks: depth, cut-multiple, kerf, diameter, layout-rule,
   cutting-length, point-angle, and the kinds fastener, drill, blade, solid. A suppliers slug
   still prints the label its package wrote.
  Done: A headless test switches a new record from sheet material to fastener, types a length,
   a diameter and a rule name, and saves; a Russian frame draws the words for Diameter and
   layout rule and no English label of ours; cargo xtask ui-rules and cargo test -p ui are
   green.
  `files: crates/ui/src/catalogue.rs,crates/text/src/messages.rs` — `92275a1`

- `[x]` **X155** one empty drawable no longer costs the whole frame
  Why: The owner's report, 2026-12-13: after importing 81_1.k3 the viewport shows four objects
   of a kitchen the saved scene holds whole, with a large contact shadow that has no body under
   it. Observed: the saved scene evaluates 2 509 drawables with no failure, but two of them
   (Part 203 and Part 209, two one-triangle bodies of the file) have a mesh with no triangles,
   because object_mesh drops zero-area faces and answers an empty MeshData on purpose.
   world_vertices refuses a frame that holds an empty drawable, so upload_scene fails and the
   viewport keeps the last picture it drew; the empty body still contributed its bounds, which
   is the shadow under nothing.
  Shape: A frame never holds a drawable that draws nothing: SceneFrame::push drops an empty
   mesh, and the two collectors do not add a body's bounds to the shadow and framing when the
   body is empty, so no shadow is cast for it either. The renderer keeps refusing an empty
   drawable, because that refusal is what proved the frame was wrong.
  Done: A scene test proves push drops an empty drawable and keeps a real one; a scene_build
   test evaluates a project holding a one-triangle degenerate object and proves the frame has
   no empty drawable, no shadow bounds for it and no failure; the owner's saved 81_1.z3l
   evaluates into a frame the renderer accepts, and an offscreen shot of it draws the kitchen;
   cargo xtask ci is green.
  `files: crates/scene/src/lib.rs,app/src/scene_build.rs,app/src/ui_shots.rs` — `ddee79a`

- `[x]` **T21** every panel admits a cutout, and the registry says so
  Why: The owner's ruling, 2026-12-13, while checking the K3 import: «вырезы допускают все
   панели». Today only the worktop and the wall-panel rows of the sheet and linear boards carry
   Operation::Cutout: a vertical, horizontal, back, drawer-box, glass-shelf, tamburat, bent,
   plinth, cornice and filler row refuse one, so the inspector hides the cutout row and the
   import of 81_1.k3 dropped three through holes whose classes were a shelf and two overlay
   walls (X154).
  Shape: Every class row whose object is a board gains Operation::Cutout, in the registry table
   and in docs/domain/classes.md's ops column, which is written from it. The edge profile and
   the hanging rail keep their own sets: a trim strip and a rod are not boards, and a rail is
   drilled, which its Holes operation already says.
  Done: A table test walks the registry and proves every board row admits a cutout and the two
   non-board rows do not; a plinth, a shelf and a back panel take a cutout through
   panel.machining.add and a hanging rail still refuses one; 81_1.k3 imports with 74 refused
   operations instead of 77, because the three through holes land as cutouts;
   docs/domain/classes.md matches the registry; cargo xtask ci is green.
  `files: crates/model/src/class.rs,docs/domain/classes.md,crates/engine/src/session.rs` — `a193989`

- `[x]` **X154** an import no longer dies on an operation a class refuses, and the bar counts what it dropped
  Why: The owner's report, 2026-12-13: importing 81_1.k3 stops with «panel.machining.add is not
   allowed for this object: the class admits no cutouts» and the objects the import had already
   made disappear from the scene. Observed: the hole loop in Document::create_panel dispatches
   panel.machining.add without asking the command first, while bands and machining go through
   dispatch_imported, which asks. A refusal ends the import's one planned edit (K18), so a
   kitchen that was already drawn is taken back out. Measured on the file: three boards state
   one through hole each — «Цоколь» 342 x 410 mm at (931, 89) and two «Полотно фасада» 596 x
   177 mm — and their classes, 101100 horizontal panel and 101200 back panel, admit Contour and
   EdgeBand and no Cutout.
  Shape: Route every operation of the import through the one guarded door: the hole loop and
   the K11 band loop ask the command's own enabled before the write, the board keeps its whole
   surface, the file still lands, and a count of what the document refused joins the reader's
   own count in the bar's not-carried sentence. The class table itself is not touched: whether
   a back panel or a shelf admits a cutout is the owner's domain question and goes to
   plan/questions.md.
  Done: The hole loop and the band loop ask the command first, a board of a class that admits
   no cutout lands whole with the import finishing, and the bar's sentence counts the operation
   it did not carry; a regression test builds a planned back-panel board with one hole and
   proves the panel lands, keeps no machining and the dropped count is 1; 81_1.k3 imports its 7
   931 nodes with three operations dropped; cargo xtask ci is green.
  `files: app/src/document.rs,crates/engine/src/panel_cmds/machining.rs,plan/questions.md` — `51ceb8a`

- `[x]` **U133** every armed tool says in the status bar what to do next, and what the keys do
  Why: The owner's request, 2026-12-08: «Не хватает подсказок, что надо делать, когда ты выбрал
   какой-то инструмент.» A tool is armed and the interface says nothing about the next step:
   the drill wants a mouth and then an axis, the ruler wants two places, a polyline wants a
   point or a close, and a maker learns each from a manual or from a mistake. K3 names the step
   in the command line of its own window; ours has a status bar that carries the selection and
   the snap but never the armed tool's next move.
  Shape: One sentence per step, owned by the tool's own draft: the armed tool answers «what
   now» and the shell prints it in the status bar's hint slot, with the keys it accepts (Shift
   for an axis, Alt to take the pointer as it is, Enter to commit, Esc to drop) and the refusal
   of the last click when there is one. The sentence changes with the draft's state — a mouth
   placed asks for a direction, a finished draft asks for the commit — so the hint is read from
   the tool, never a second state machine beside it. A tool that shows a card keeps its numbers
   on the card and its words in the bar: the hint never covers the model and never repeats a
   label the card already prints.
  Done: A frame test arms each tool of the ribbon that has steps, runs the clicks it needs and
   asserts the bar's sentence after each one, in the language of the interface; a tool with a
   refusal prints the refusal where the step was, and Escape restores the idle sentence. The
   hint of every armed tool is a Message, so a missing one fails the gate rather than printing
   an empty bar.
  `files: app/src/status_bar.rs,crates/ui/src/drilling.rs,crates/text/src/messages.rs` — `14a0a5c`

- `[x]` **K15** an object whose K3 class we do not carry arrives as the primitive its shape is, or as a counted mesh
  Why: The owner's rule, 2026-12-05, recorded as ADR 0270: «если у нас нет класса
   соответствующего классу объекта к3, то, если его можно создать примитивом, создать
   примитивом». Today every body the class table cannot name is written through
   `object.mesh.create`, so a plinth, a spacer or a rail that is literally a box arrives as a
   triangle soup: its three sides cannot be typed, its card has no shape, and a maker who came
   from K3 cannot do to it what K3 let them do.
  Shape: Measure the fit in the reader, never guess it: `k3/body.rs` answers the shape a welded
   body's surface is — a box when its six faces are axis-aligned, opposite and equal within the
   document's tolerance, and a regular curved solid when its section is the circle its numbers
   state — and `plan.rs` carries `PlannedKind::Primitive { shape }` beside `Body`, so a neutral
   answer stays neutral. The shell creates it with the command that already builds that shape
   (`object.cuboid.create` for three sides, `object.primitive.create` for a sphere or a cone)
   in the same edit scope, and the class stays unclassified as K9 says. Anything that does not
   fit a primitive is the mesh it is, and both counts go to the log and `plan/debt.md` when the
   fit has a corner it cannot state. One clause of the ADR is the test's ruler: a box with a
   two-degree skew is not our box.
  Done: A K3 body that is a 70 x 483 x 16 box and carries no class the table knows arrives as a
   cuboid whose three sides are those numbers and whose card resizes it; a body that is a
   sphere or a cone arrives as that primitive with the parameters its surface states; a
   supplier's hinge stays a mesh and the import counts it as one; a box with a two-degree skew
   stays a mesh, because the fit is measured and not assumed; the class of every such object
   stays unclassified and the card says so; the whole import is still one undo entry; `cargo
   xtask ci` is green.
  `files: crates/import/src/k3/plan.rs,crates/import/src/k3/body.rs,app/src/document.rs,docs/domain/k3-file.md,plan/debt.md` — `9bcaef2`

- `[x]` **U159** a joint is authored from the card's end row and can be selected
  Why: K13 landed the joint as a record: its commands, its derived lines, the contact-patch
   rule and a card that lists the joints naming a panel. What a person cannot do is author one:
   connection.create, connection.joints.set and connection.rule.set are Place::Api, so a joint
   exists only for the command line and the assistant, and a joint cannot be selected at all
   because a selection names nodes.
  Shape: The card's «Крепёж» row of an end gains a second-panel picker and a rule picker; a
   gesture authors a joint from the end a person picked and the board it stands against; a
   click on a joint's line in the viewport selects the joint, so the card edits the one a
   person means.
  Done: A test drives the card from a session: a fastener row on an end gains a second panel
   and becomes a joint with one undo entry, the patch switch and the rule picker write their
   own fields, and the joint's row is selectable by id. cargo xtask ci is green.
  `files: crates/ui/src/joints.rs,crates/ui/src/panel_card.rs,crates/engine/src/connection_cmds.rs,crates/ui/src/inventory.rs` — `5cd166f`

- `[x]` **I7** a downloaded hardware set becomes catalogue records joined by article
  Why: A shop brings its own library — a folder tree of models, an XML nomenclature base and
   sometimes a `.config` descriptor, measured in I1 — and the owner's ruling of 2026-12-14 kept
   the import here and moved the catalogue elsewhere: I7 is reading those files as 3D models
   and recognising what they hold, while making them catalogue records joined by the article is
   O42. What the corpus states is why the reader had to change: 4 890 of the 6 810 documents
   hold more than one model root — a hinge beside the two cups it ships with — and 680 planned
   nothing at all, every one of them a Kinvaro L-80 lifting mechanism whose single root is a
   `4005` semi-finished part holding its brackets as instances.
  Shape: Two changes in the reader. A `4005` semi-finished part is a container of the
   components it places, not a kind to skip. A library document that plans more than one root
   model is wrapped in one group named after the document's own `Article.Name` (the words
   before a `\r`), and the group is the file's node in the tree; a `Kind::Model` product scene
   is not wrapped, because its roots are the product's own parts, and a document that plans a
   single node gets no level above it. The probe `cargo run -p import --example sets --
   local/basis/sets` is checked in with the task, because it is how the same numbers are
   measured again.
  Done: `scene.rs` proves the group of several models, the single model left bare, a product
   scene keeping its parts at the root, and a `4005` part as a group of its components;
   `app/src/document.rs` imports `testkit::basis::hardware_pair` end to end — two models as one
   group named `Держатель`, and one undo taking it back out; the owner's 13 hardware documents
   and 32 fragments leave no more than one sibling at the root, and the corpus goes from 680
   documents that planned nothing to 129, each named in the report; `cargo xtask ci` is green.
  `files: app/src/document.rs,crates/import/src/basis/scene.rs,crates/import/examples/sets.rs,crates/testkit/src/basis.rs,docs/domain/basis-file.md` — `5d9d7e5`

- `[x]` **K13** the connection is the document's own record: the panels a joint joins, its details and the lines it derives
  Why: O35's domain fixes the shape and stops there (docs/domain/fasteners.md §5, §8): the
   class row 50.13, the two refusals and the purchase line of a one-sided run are in the tree,
   while the thing a shop makes — a joint with its connector, its rod and its dowels — has no
   record at all. A fastener line is authored by hand on a panel's end (O14) and the program
   never learns the second panel it crosses, so the count, the plug over an exposed bore and
   the two-sided joint's purchase rows cannot be derived, and deleting a panel leaves the line
   naming nothing.
  Shape: The domain's own shape: a project-level record with a stable Id and no Placement of
   its own (its frame is the surface it is anchored to), naming the panels the joint joins and
   the surface each contributes, the span or the count, the layout rule of this joint, the
   per-detail choices and the plug family. One command per act — create from two panel
   surfaces, edit the rule and a detail, remove — one undo entry each, selectable by id and
   named by the panels it joins. Lines and bores stay derived (Project::holes, the panel
   evaluation) and are never stored, so the card shows them and offers the way to the record
   instead of editing a line (ADR 0150). A deleted panel keeps the record and reports it as a
   diagnostic (§4.5); copying a pair carries the connection and copying one panel does not. The
   order package reads the record for its fittings and purchase tables, the rule is a closed
   table with declared results per joint (ADR 0260) that the workshop's standard overrides, and
   the inspector carries the four findings the domain names: a bore with no wall, two
   connections in one stack, a plug over nothing, a record whose panel is gone.
  Done: A test authors a two-sided joint between an 18 mm shelf and an 18 mm side and asserts
   that the connection derives the lines and the bores of the parts the rule names, that the
   derived count reaches the order package as one row per part of the joint, and that moving
   one panel moves the lines with it. Deleting a panel of the joint leaves the record and
   reports the diagnostic instead of dropping it, copying the pair carries the connection and
   copying one panel does not, a workshop's own rule table replaces the shipped pitch with no
   code change, and save/load and undo/redo keep one record and one history entry per act
   (schema bump deletes the previous loader, §4.5). cargo xtask ci is green.
  `files: crates/model/src/project,crates/engine/src/inspect.rs,crates/export/src/rows.rs,crates/ui/src/panel_card.rs,docs/domain/fasteners.md` — `efd2396`

- `[x]` **I6** banding and machining become panel operations
  Why: The parametric layer of a panel is why a Basis scene is worth importing: `Butts` give
   one band per contour segment (material, thickness, width, allowance, overhang), `Cuts` give
   the machining with the program's own numbers (`typ` 2 is a groove: width 17.9, depth 8,
   offset 90), and a `4006` gives a cutout with its contour and tool trajectory. Our `Panel`
   has edge banding per segment and `Machining` with cutout, groove, milling and fastener kinds
   (ADR 0150).
  Shape: `Butts` to `EdgeBanding` on the `Elem` segment, the material by its code, width,
   thickness, allowance and overhang, and a band whose width reads 0 takes the panel's
   thickness (the measured files leave it out, as the K11 debt states); `Cuts` to `Machining`
   (a groove with width, depth and offset; a cutout from the contour) anchored by `Elem` or the
   face; a `4006` to a cutout from its contour; an unproven `typ` is counted and reported,
   never guessed.
  Done: A synthetic panel with four bands and a groove imports with the band widths,
   thicknesses and the groove's numbers; a band with width 0 becomes the panel's thickness; a
   cut with an unproven `typ` is counted and named in the report; the import is one undo entry;
   `cargo xtask ci` is green.
  `files: crates/model/src/panel/machining.rs,crates/import/src/lib.rs,docs/research/fr3d` — `092a157`

- `[x]` **T20** group 10 is named after the case, not a function, and no digit moves
  Why: The heading of group `10` said «Хранение» / Storage while the group holds the case's
   panels, facades, drawers, tamburat and bent parts; a maker reads a shelf as a kind of
   storage and the tree then lies about what a part is. The owner chose the rename over a
   renumbering on 2026-12-13.
  Shape: The family row keeps its digits and takes the slug `case` and the labels `Case` /
   «Корпус», with `storage` and «Хранение» kept as search aliases so the old word still finds
   the tree. The document's family paragraph, its §2 family row, §3, §5 and §7.1 wording
   follow. ADR 0294 records that the group names the section of the work, and 0145's status
   points at it. No code, type or variant digit moves and no schema version is bumped; the
   order package's `classes` row changes with the registry.
  Done: The registry, the document and the picker name group `10` the case; `Хранение` still
   lists the case's classes; the exported family row reads `case,Case`; `cargo xtask ci` is
   green.
  `files: crates/model/src/class.rs, crates/text/src/messages.rs, docs/domain/classes.md, docs/decisions` — `cab452c`

- `[x]` **P35** the developer wiki is a checked, ordered book built into HTML
  Why: the owner reads the program's internals as a book, a newcomer needs it in Russian, and
   the tree has only domain prose and ADRs
  Shape: docs/wiki/<book>/ holds one Markdown file per chapter with frontmatter (order, part,
   title, status, files, requires); cargo xtask wiki checks it and builds a static HTML book
   into target/wiki, no JavaScript
  Done: cargo xtask wiki check passes over both books and the developer book builds; the niche
   chapters read end to end
  `files: docs/wiki,xtask/src/wiki.rs` — `37d1b54`

- `[x]` **U146** a corner treatment is a button and a parameter window, not a row of fields
  Why: The owner, 2026-12-11: choosing a corner shape is a combo box that grows its radius or
   two chamfer fields to the right, which does not fit the card; the same problem is coming for
   every parametric treatment, because each will carry several parameters. The main card must
   stay short: a button with the chosen operation's name, whose hover lists its parameters, and
   a window that holds the type and the fields.
  Shape: One window host in ui draws an operation's parameter card: an area on Order::Middle
   over the scene, declared to Chrome and to one HOST_OWNERS row, opened by the control in the
   card, closed by its own close or Escape, committing one command and one undo entry. The
   corner row becomes a button labelled with the chosen treatment's name (None, Radius,
   Chamfer) and a hover that lists the angles and lengths it holds; pressing it opens the
   window with the treatment list and that treatment's fields, which is where the radius, the
   incoming and the outgoing lengths live. The window is the first consumer of a shape the
   fastener line reuses in U147, so it is built in ui and named as an operation card, not as a
   corner dialog. The old inline combo and its fields leave the card; `panel.corner.set` and
   its clear stay. An ADR records the parameter card as the panel card's pattern.
  Done: A headless test presses the corner button of a rectangle panel, sees the window with
   the three treatments, picks a radius, types it, confirms, and the document holds it as one
   undo entry; Escape closes without a write; the button prints the chosen treatment and its
   hover names the radius; the window is chrome, so a click on it picks nothing in the scene;
   the card is no wider than the panel; the shot is looked at in both themes; cargo xtask ci is
   green.
  `files: crates/ui/src,app/src/main.rs,app/src/side_panels.rs,xtask/src/ui_rules.rs,crates/text/src/messages.rs,docs/decisions` — `d226d8d`

- `[x]` **U143** every inspector section starts folded
  Why: The owner, 2026-12-11: every section of the right panel starts open, so the first screen
   is a wall of headers and text; all sections should start folded.
  Shape: PanelCard, ObjectCard, ContainerCard, CameraCard, LightCard, InstanceCard,
   DrillingCard and PropertiesCard pass default_open false to section(), and the pivot section
   follows. The transform is one section of its own now (U145) and stays open by default,
   because it is the live readout of a carried piece; every other section starts folded. Fold
   state stays egui memory, so a section the person opens stays open for the session and per
   card. The tests that read a section body open it by clicking its disclosure header through
   one helper; U136, U144 and U145 land first because they settle the card's reading order and
   which block never folds.
  Done: A headless test draws each card fresh and asserts the section titles are drawn and
   their bodies are not, except the Transform block, which is open; a click on one header draws
   its body; the object, panel and container tests still read their inner rows through the
   helper; the offscreen card shots are looked at in both themes; cargo xtask ci is green.
  `files: crates/ui/src,crates/text/src/messages.rs,app/src/ui_shots.rs` — `c4888b3`

- `[x]` **I5** a hardware document's constructive bodies become our objects: extrusion, revolution, sweep and boolean
  Why: A `.f3d` model is a constructive tree, not a mesh: 2004 extrusions of a contour (a
   negative thickness is the other side of the plane), 2002 revolutions, 2001 sweeps and 1004
   union or difference, with the drill cylinders of I4. Our `model::Object` carries
   `Feature::Extrude` and boolean steps but no revolve or sweep, so this task starts with one
   decision: add the missing features to `model`, or bake those leaves to meshes.
  Shape: Walk the CSG tree into one object per root — a `Path` plus `Extrude` for a 2004, a
   boolean step per 1004 with its operand as a `ToolBody`, the leaf's material on the object,
   the sign of the thickness, the placements. A 2002 or 2001 leaf becomes a mesh (or a new
   feature, per the owner's answer filed in plan/questions.md) and says so in the report; an
   unknown `CSGType` and an operand count other than two are refusals.
  Done: A synthetic `.f3d` with a profile and a difference lands as one object with the
   expected features, material and placement; a negative thickness extrudes the other side; a
   2002 leaf is imported as a mesh and reported as baked; an unknown `CSGType` is a readable
   error; `cargo xtask ci` is green.
  `files: crates/model/src/object.rs,crates/import/src/lib.rs,docs/research/fr3d` — `65b898c`

- `[x]` **U150** the panel card puts banding and fasteners above the shape, and the end trims inside it
  Why: The owner, 2026-12-11: the panel card's sections are in the wrong order. Edge banding
   belongs under the material, fasteners under the banding, and the end trims belong in the
   shape beside the outline. «Изогнутые торцы» is the wrong word: a bow is a «прогиб».
  Shape: The card's sections read Material, Surface, Banding, Fasteners, Shape (Outline, end
   trims, «Прогибы торцов», end bevels), Machining (cuts), Diagnostics. The four end-trim rows
   move out of Dimensions into Shape; the SectionBowedEdges message becomes «Прогибы торцов»;
   the fasteners section leaves the machining block for its own place above Shape, so the
   machining block keeps the cuts only. Each section keeps the rows and the commands it has
   today, so only their order moves.
  Done: A headless test reads the section headers in draw order and asserts the sequence; the
   end-trim rows draw inside Shape after Outline; the Russian table reads «Прогибы торцов» (and
   the English the matching word); the fasteners list still draws and its actions still
   dispatch; the offscreen shot is looked at in both themes; cargo xtask ci is green.
  `files: crates/ui/src/panel_card.rs,crates/text/src/messages.rs` — `2b3cd92`

- `[x]` **U149** the X/Y/Z labels sit against their fields, and the coordinate fields are the size fields' width
  Why: The owner, 2026-12-11: in the transform the axis letters stand in the label column far
   from their boxes and should be right-aligned against the field, and the coordinate and
   rotation fields are wider than the panel size fields, so the card draws two field widths.
  Shape: form::labeled gains the axis row's layout: the label column right-aligns the letter
   against the field, so X, Y and Z touch the box. draw_axis drops its available - 28
   arithmetic and asks the shared scrub for the size fields' width (scrub::FIELD_WIDTH), so the
   transform, the panel's size and the end trims draw one column of boxes. The values, the
   ranges and the drag are unchanged.
  Done: A headless test reads each X/Y/Z label's right edge and its field's left edge and
   asserts the gap is the row's own spacing, not the label column; the transform fields' width
   equals the panel size fields' width; the rotation rows do the same; a drag still writes
   through node.placement.set as one undo entry; the offscreen shot is looked at in both
   themes; cargo xtask ci is green.
  `files: crates/ui/src/placement_card.rs,crates/ui/src/form.rs,crates/ui/src/scrub.rs` — `068d810`

- `[x]` **U148** the material section is three rows on both sides: a record and a number, or a name and a number
  Why: The owner, 2026-12-11: the material section must read as one grid. «Материал» shows only
   the material row and the thickness row; «Толщина» only the name row and the thickness row,
   so the section's height does not jump. The material row and the name row drop their labels
   (the switch above already names the side), and an unnamed board's name defaults to «Плита
   <thickness>».
  Shape: «Материал»: the switch, one full-width record control without a «Материал» label, and
   the read-only thickness. «Толщина»: the switch, one full-width name field without a «Name»
   label, and the thickness scrub. The name field's placeholder is the one message «Плита {}
   мм» built from the board's number, so an empty name reads as the board; the property stays
   empty until the maker types, and the package's own fallback stays. The record control keeps
   its truncation. This drops the read-only name row that widens the card and equalises the two
   sides' row count.
  Done: A headless test with a record named «White melamine chipboard 18 mm» draws both sides
   in the inspector's 300 pt column and asserts neither draws wider than 300.5 pt and that the
   record-or-name row and the thickness row stand at the same y on both sides; the material
   side draws no name row and no «Материал» label, the thickness side no record row and no
   «Name» label; an unnamed board's field shows «Плита 18 мм» and its property is still empty;
   one undo still takes a typed name and number back; the offscreen shot is re-taken with that
   record name and looked at; cargo xtask ci is green.
  `files: crates/ui/src/panel_card.rs,crates/text/src/messages.rs` — `327a8fb`

- `[x]` **X153** a long record name widens the panel card, and the section's height moves when the side flips
  Why: The owner's report, 2026-12-11: the material section's width still jumps when switching
   «Материал» for «Толщина». Measured headlessly on the sample shelf at the inspector's 300 pt
   column: a board named «White melamine chipboard 18 mm» makes the card draw 390 pt on
   «Материал» and 300 pt on «Толщина»; with the fixture's «Chipboard» both are 300, which is
   why the offscreen shot did not show it. The widest drawn text is the read-only name row (the
   record's name, right edge 356), which the card repeats and does not truncate.
  Shape: The Material side draws the record's name a second time as a read-only row
   (show_material's MaterialName row) and that row is unbounded, while the combo itself
   truncates; the two sides also draw a different number of rows, so the section's height moves
   with the width.
  Done: Measured with the record named «White melamine chipboard 18 mm»: a test draws the card
   at the inspector's 300 pt column on both sides and asserts neither side draws wider than the
   column and the section's height is the same on both; the offscreen shot is re-taken with
   that name and looked at; flipping the switch moves neither an edge nor a row.
  `files: crates/ui/src/panel_card.rs` — `9846cbe`

- `[x]` **K27** an 8.0 kitchen's scene tree reads, and a panel's trailing block is decoded
  Why: The owner's 81_1.k3 (8.0.1093.25324, 28 395 796 B, a kitchen; in local/k3) still refuses
   at its scene tree after K26: its pool frames exactly as the wardrobe's does — 743 blocks,
   774 prototypes, the page count it declares — and its records are the same grammar, but a
   type-14 panel container's children end 389 bytes before its node, where the 8.0 wardrobe
   writes 8. Accepting any trailer after a panel's children frames six false root streams
   inside the parameter area and makes the wardrobe's own tree read a wrong root, so the block
   has to be understood rather than skipped. Measured 2026-12-11: the trailer's first four
   bytes are u32 2, the panel is 720 × 554 × 16 mm, and the block carries the panel's own
   dimensions and a run of records that look like (u8 17, u16, u16) keys — not proved.
  Shape: One rule replaces the constant: a type-14 container's trailing block is decoded from
   both 8.0 files — the wardrobe's 8 zero bytes and the kitchen's 389 — and the panel's end is
   proved by it, the way a counted tail is proved by the corners it names. The 7.x samples keep
   ending exactly on their node. 81_1.k3 is 28 MB and gitignored, so the gate's numbers need a
   sample that can be carried or a measurement the docs state and a test re-reads from the
   local copy when it is present. The pool scan costs 31 s on that file today; if it stays a
   gate path, it is worth narrowing to the announced blocks.
  Done: 81_1.k3 imports its products, panels, names and sizes, and the numbers are recorded in
   docs/domain/k3-file.md and checked by the gate; a panel trailer this build does not know is
   a sentence naming the byte, never an empty tree; the wardrobe and the 7.x fixtures reproduce
   their recorded numbers unchanged, and one test reads a 7.4, a 7.6 and an 8.0 project through
   the same path.
  `files: crates/import/src/k3/scene.rs,crates/import/src/k3/pool.rs,docs/domain/k3-file.md,plan/notes` — `a96b007`

- `[x]` **K28** a face with a grid of holes refuses the K3 kitchen, and the clipper stalls on the rings a bridge leaves
  Why: The 8.0 kitchen's conversion stops on a face whose outer ring is 880 × 2090 mm with
   eight holes in a 2 × 4 grid 30 mm apart: the bridge's one-mouth search finds no clear
   channel and refuses the file at 25 520 820 («a hole has no visible vertex on its face's
   outer contour», measured 2026-12-12, K27). A mouth search over every hole vertex splices
   that face, but the ear clipper then stalls on the ring it leaves, and a face with two 12 mm
   circular holes at 25 511 534 stalls too — the bridge, not the holes, is what refuses.
  Shape: Decide how a face's holes reach its ring and how the clipper copes with the zero-width
   cuts: the standard hole elimination (a hole sorted by its leftmost point, linked into the
   ring or the hole before it by a ray in −x, never checking the other holes) replaces the
   visibility search, and the clip is proved on the kitchen's grid face and its two-hole face.
   plan/notes/K27.md holds the four variants already tried and the fixtures' numbers that must
   not move.
  Done: 81_1.k3 converts its boards — 127 panels with names and sizes — and the wardrobe, room,
   cabinet and 7.4 fixtures reproduce their recorded counts; a face the bridge still cannot cut
   is a sentence naming the byte, never an empty body.
  `files: crates/import/src/k3/face.rs` — `a96b007`

- `[x]` **U158** the tree drops the Scene row and gathers a product's parts by role
  Why: The owner, 2026-12-11: the tree's top row says *Scene* and holds everything, which tells
   a maker nothing while there is only one root; what a maker looks for is the meaning of an
   object — standing on the floor, hung on a wall, cut from linear stock, the rest — so the
   tree should read by role and not by container. The roles are in the document already: a
   product's class carries its `Mount` (floor or wall, ADR 0097) and a long part is a class
   measured by length from linear stock (`20.01` worktop, `20.02` plinth, `20.04` wall panel,
   `Supply::MadeFromLinear`).
  Shape: The root row goes and the meaning groups take its place: **elements of the top**
   (products whose class mounts on a wall), **elements of the bottom** (products that stand on
   the floor), **long parts** (a class supplied from linear stock and measured by length — a
   worktop, a wall panel), **the room** (the objects that belong to the room rather than to a
   piece of furniture — walls, windows, doors, skirting — which has no class family of its own
   yet, so the group waits for it) and **other** (objects, groups, cameras, lights and any
   class this build does not carry). Each group is a row with a count that opens and closes as
   the tree's containers already do, and a product's own parts stay inside the product; a group
   with nothing in it draws no row, so the room appears the day the document holds a room
   object (plan/questions.md). The grouping is **presentation only** (the owner, 2026-12-11):
   the document keeps its flat tree and its commands, no revision moves when a group opens, and
   nothing about it is an undo entry. Every role is read from the class traits the registry
   already answers — `TraitSet::mount`, `Measure`/`Supply`, and later the room's own family —
   never from a name match, so a title typed by a maker cannot move a part from one group to
   another.
  Done: The tree draws no Scene row; the top level is the four meaning groups with a count
   each, a floor product under the bottom group and a wall one under the top, a worktop and a
   wall panel under the long parts, and everything else under *Other*; opening and closing a
   group writes no revision; a frame test builds a floor product, a wall product and a worktop
   and asserts the three rows, their counts and that pressing a part inside a group still
   selects it; the decision is recorded and cargo xtask ci is green.
  `files: crates/ui/src/scene_tree.rs,crates/model/src/class.rs,app/src/frame_tests.rs,docs/decisions,crates/text/src/messages.rs` — `ead68c6`

- `[x]` **I4** a Basis drilling is imported as a line, and a drill cylinder never becomes a body
  Why: The owner's ruling of 2026-12-12: a drilling is imported as a drilling line, and a
   cylinder that denotes a drilling is never imported as a body. Measured in I1: a component's
   `Hole` is a point, an axis, a radius and a depth, with `DrillMode` 1 or 2; eight holes also
   carry a `Contour` of circles (drill points) and closed chains (slots); and a `3000` object
   is a cylinder repeating the same numbers, subtracted from the body by a `1004` step. Our
   document has `DrillingSegment` with a main and a response bore (ADR 0272), so the file's
   numbers map onto it directly.
  Shape: Compose the instance's placement with each `Hole`'s frame (origin the point, local +Z
   the axis) into a `DrillingSegment`; a `3000` object contributes the same line through its
   `Trans` and local direction and no geometry; a `1004` difference whose tool is a drill
   cylinder keeps its other operand and drops the step. `Depth` becomes a blind bore;
   `DrillMode` is kept as a property and not interpreted, because I1 could not prove it. Two
   records are one when point, axis, radius and depth are equal. For a `Hole` pattern each
   circle becomes a segment on the same axis and depth, and a closed chain is left to the
   panel-machining task and reported.
  Done: A synthetic document with one instance and two component holes lands two
   `DrillingSegment`s with the right world point and axis; a `3000` body produces the same line
   and no mesh object; a difference whose tool is a drill cylinder keeps its operand and no
   boolean step; two identical records dedupe to one; the import is one undo entry; `cargo
   xtask ci` is green.
  `files: crates/model/src/drilling.rs,crates/import/src/lib.rs,app/src/document.rs,docs/research/fr3d` — `a57555b`

- `[x]` **P34** a stream starts and closes its own task in the files it owns
  Why: The owner, 2026-12-12: the I4 session kept its note true for a day and could do nothing
   else — the tool refused `start`, `close` and `unstart` in a stream checkout, so the plan
   read `idle` while a task was being built and the state of the work lived in the session's
   memory until the primary closed the entry. `plan/` has one writer for its shared files, and
   that is right; the two halves of the plan — the order and the session's own note — had one
   writer but not one owner.
  Shape: The stream's own checkout writes the two files it owns and nothing else: `task start`
   writes `plan/SESSION.<key>.md`, `task close` appends `<!-- z3l-closed <hash> <date> -->` to
   `plan/notes/<ID>.md` and deletes the session, `task unstart` deletes it. The gate reads both
   — a stream's live task is its note's `task:` line, and a note's marker closes the task for
   the tree that holds it. The primary folds: `task close <ID>` without `--commit` takes the
   hash the marker names, marks the entry, moves it to `## Done` and takes the marker out, so
   at rest the backlog is the one home of the state. The tool's root is the checkout the
   command runs in, resolved at run time as the nearest directory above the working one holding
   both `plan/STATUS.md` and `Cargo.toml`, so a worktree and the primary may share a build
   directory.
  Done: A stream checkout's `start`, `close` and `unstart` write only its own two files and
   leave the shared plan byte-identical; the gate passes with a live note and no marker, and
   again with a marker and no note; the primary's `task close` takes the marker's hash into the
   backlog and leaves the note without it; a `[~]` marker beside a closed note is a violation
   the gate names; `cargo xtask ci` is green.
  `files: state-contract/src/cli/write.rs,state-contract/src/notes.rs,state-contract/src/validate.rs,state-contract/src/lib.rs,xtask/src/main.rs,AGENTS.md,docs/decisions` — `a57555b`

- `[x]` **U157** the scene tree's panel is as wide as the inspector's, and it scrolls sideways
  Why: The owner, 2026-12-11: the scene tree's panel is wider than the inspector, so the model
   starts off-centre and the tree still cuts long names. Two panels of one window should be one
   width, and a name that does not fit is read by scrolling sideways rather than by widening
   the card.
  Shape: The left panel takes the right panel's width: one width value in the workspace
   settings, the fold and the animation unchanged, and the two panels named by it so neither
   can drift. A row wider than the panel scrolls horizontally in its own area — the tree keeps
   one horizontal offset for the whole list, so the levels stay in the column a maker reads,
   and the offset returns to zero when the tree is re-rooted or reopened.
  Done: Both panels draw at one width, the tree's rows scroll sideways inside it, and no card
   widens the panel; the narrowest window still fits the pair and the scene rectangle between
   them; a frame test measures the two panel rectangles equal and scrolls the tree by a drag,
   asserting the offset moved and that no row grew the panel; cargo xtask ci is green.
  `files: app/src/side_panels.rs,crates/ui/src/scene_tree.rs,crates/ui/src/settings.rs,app/src/frame_tests.rs` — `6c2ef0a`

- `[x]` **U156** the step fields are in the bottom bar's settings menu too
  Why: The owner, 2026-12-11: the two steps that decide what a hand lands on (U151) are three
   pages deep in the workspace settings, while the hand that needs them is at the model. The
   bottom bar's settings menu is the surface a maker already opens next to the scene.
  Shape: The bottom cluster's settings popover gains the two rows — «Шаг смещения» in
   millimetres and «Шаг угла поворота» in degrees, the same scrubbing field, the same ranges,
   the same hint — writing the same `Settings.snaps` values the Settings page does, so the two
   surfaces cannot disagree and neither is a copy. The rows stand at the top of the popover,
   before the display strengths, because they change what a drag lands on rather than how the
   picture is painted.
  Done: The cluster's popover draws both step rows; editing one writes the workspace value the
   Settings page shows and the gesture reads, and the change reaches the next drag without a
   restart; a zero still means no step; a frame test opens the popover, types a step into each
   row and reads the value the settings hold, and the same value is what a frame's `Target`
   carries; cargo xtask ci is green.
  `files: app/src/view_cluster.rs,crates/ui/src/settings.rs,crates/ui/src/scrub.rs,crates/text/src/messages.rs,app/src/frame_tests.rs` — `378b430`

- `[x]` **T19** the pan, the turn and the band are drawings and no letters
  Why: The owner, 2026-12-12: our hand is an ugly drawing and he wants the sample's; the free
   turn's ring with a head reads as nothing in particular and he wants the two-arc arrow of
   every 3D editor; and the band's cells must not print letters beside their glyphs.
  Shape: hand.svg takes the sample's open hand, solid in the view ink at 38 % coverage;
   rotate.svg becomes two arcs with a head at each end and a pivoted diamond at the centre, and
   object-rotate.svg the same ring around the body; TransformMode::cell draws the glyph alone,
   the key moving into the hover and the accessible name.
  Done: The three files pass the icon tests on footprint, coverage and ink; the band draws five
   glyphs and no letter, and a cell still answers to the name that carries its key; the
   interface shots are looked at; cargo xtask ci is green.
  `files: assets/icons/view/hand.svg,assets/icons/transform/rotate.svg,assets/icons/transform/object-rotate.svg,crates/ui/src/transform.rs,app/src/frame_tests.rs,docs/decisions` — `2b4b168`

- `[x]` **T18** the two measured object tools wear the sample's marks
  Why: The owner, 2026-12-12: two icon samples to follow. The band's measured pair drew the
   body beside a single arrow and a small ring; the sample draws the body with the four-way
   cross for the move and inside the ring for the turn, so the two tools read as the family
   they are.
  Shape: object.svg: the body with the four-way cross of transform/move broken 1.5 units clear
   of its silhouette; object-rotate.svg: the same body inside the ring of transform/rotate, at
   radius 8. Same body, same inks, same stroke weights in both, so a cell is told by the mark
   alone.
  Done: The two files draw the sample's composition in the guide's grammar; cargo test -p ui
   --lib icons passes on the footprint, the coverage and the ink; the interface shots are
   looked at; cargo xtask ci is green.
  `files: assets/icons/transform/object.svg,assets/icons/transform/object-rotate.svg,crates/ui/src/icons.rs` — `020ae15`

- `[x]` **I3** a Basis scene becomes our document: panels, meshes and placements
  Why: A `.b3d` is the closest thing to our document: a tree of blocks, 4002 panels with a
   contour, a thickness, a material and edge banding, and 3001 instances of components whose
   multi-material meshes sit in `TriData`. The owner's first stage is exactly this conversion —
   3D bodies and parametric data into our own panels and primitives — and none of it is built.
  Shape: The tree (Obj/Objs, Trans composed parent ∘ local); a 4002 into `model::Panel` (the
   rings of lines, arcs and circles into the outline with its holes, the solid 0..Thick, the
   origin moved to the outline's minimum corner with the translation compensated, Mat as
   name\rcode); a 3001 into one mesh object per `TriData` part, each part's material carried; a
   1005 into a container; 1001, 9000, 8001, 8002 and 8100 skipped and counted; the whole scene
   one undo entry, the way import_project does it for `.k3`. A `Bent` panel is refused with a
   sentence, never flattened. Materials are matched by name, the record's thickness coming from
   the panel.
  Done: A synthetic scene with a block, a panel with a round hole and a banded edge, and an
   instance of a two-material mesh lands as one container with the panel, the hole ring, the
   band and both mesh parts, in one undo entry; a bent panel is refused naming its object; the
   skipped kinds are counted and reported; `cargo xtask ci` is green. (The owner's `шкаф.b3d` —
   11 panels, 32 instances — is measured by the research script and checked by hand.)
  `files: crates/import/src/lib.rs,app/src/document.rs,crates/model/src/panel/mod.rs,docs/research/fr3d` — `5d8127f`

- `[x]` **U155** the scene's shading is one cell with a menu instead of five cells
  Why: The owner, 2026-12-11: the scene's shading is five touching cells in the bottom bar —
   Shaded, Shaded with edges, Wireframe, Hidden edges, and the rest of the set — and that band
   is the widest thing in a toolbar which now has to hold the transform tools and the axis
   picker too (U153). A fill is one setting with a chosen value, not five tools standing beside
   each other.
  Shape: The five cells become one cell: the style in force drawn as its own icon and caption,
   and a chevron that opens the list of every `ShadingStyle` as a menu of rows with a tick on
   the one in force, in the same grammar the method lists and the node menus already use. The
   band is no longer a state band, so pressing the cell never changes the style by accident;
   the menu closes on a choice, on Escape and on a press outside, and the cluster keeps its own
   width.
  Done: The bottom bar draws one shading cell whose face is the style in force; its chevron
   opens a menu with every style, the current one ticked; choosing a row changes the active
   leaf's style and closes the menu, Escape closes it and changes nothing; a frame test opens
   the menu, reads the rows, chooses one and asserts the leaf's style, and asserts the cluster
   is narrower than before at the same window width; cargo xtask ci is green.
  `files: app/src/view_cluster.rs,crates/ui/src/display.rs,crates/text/src/messages.rs,app/src/frame_tests.rs,crates/ui/src/icons.rs` — `777e7d6`

- `[x]` **P33** a development build carries line tables and no local variables, and the daily loop is three times shorter
  Why: Measured on this 16-core machine, 2026-12-12, in a target directory of its own so no
   other session held the lock: a cold `cargo build -p app` is 3 min 25 s (429 units, 2469 s of
   unit time on 12 cores of parallelism), of which codegen is 1451 s and type checking 607 s;
   our own crates are 14% of it and the rest is the dependency graph. The everyday loop is what
   a session feels: one edited file of `app` plus the link is 12.2 s, and a touch of `units`
   that fans out to 16 crates is 25.8 s. Nearly all of that is DWARF: the debug binary is 890
   MB, because the dev profile carries the default `debug = 2` and nothing in the tree ever
   asked for local variables.
  Shape: One line: `debug = "line-tables-only"` in `[profile.dev]`, with a comment that carries
   the numbers and the way back — `CARGO_PROFILE_DEV_DEBUG=2 cargo build` restores the full
   DWARF for the session that wants a debugger, and a panic backtrace keeps its file and line
   without it, which is what this project reads one for. `[profile.dev.package."*"] opt-level =
   2` is not touched: 86% of a cold build is the dependency graph, and every number in
   `docs/performance.md` was taken with that setting, so changing it is a separate decision
   with its own measurement.
  Done: A cold `cargo build -p app` in a fresh target directory is under 2 min 30 s and the
   binary is under 300 MB; touching one file of `app` and rebuilding is under 4 s and a touch
   of `units` under 10 s; `cargo xtask ci` is green, and `plan/notes/P33.md` carries the
   before/after table and the reason the dependency profile was left alone.
  `files: Cargo.toml` — `64e2dc8`

- `[x]` **U154** the pan takes a hand, and the crosshair becomes the move tool's icon
  Why: The owner, 2026-12-11: the pan gesture wears a four-way crosshair, which every editor
   uses for move, while a hand is what a maker knows as *pan*; and the transform tools that
   arrive in the bottom bar (U153) have no faces of their own — the object move is the only one
   with artwork. One icon means one thing, so the crosshair goes to the tool it names.
  Shape: The pan gesture takes a hand: a new `assets/icons/view/hand.svg` drawn on the 24 grid
   in the one-ink rule (ADR 0047, 0090), and `view/pan` keeps its crosshair for the move tool —
   moved to `assets/icons/transform/move.svg` so the theme table says which family it belongs
   to, since a renamed or moved icon is an API change and is updated in `crates/ui` in the same
   commit. `transform/select` (an arrow), `transform/rotate` (a ring with an arrow head) and
   `transform/object-rotate` are drawn beside the existing `transform/object`; each is one ink,
   symmetric on the grid and readable at the point size the bar draws. The README theme table
   and the audit's measured set move with them.
  Done: The pan button draws a hand and the move cell draws the crosshair that pan used to
   wear; select, rotate and the object turn draw their own icons in the transform family; every
   new or moved file has its README row, the audit's coverage numbers are re-measured, and the
   empty-file fallback test still holds for each; a frame test presses the move cell by its
   icon's published label and reads the mode; cargo xtask ci is green.
  `files: assets/icons/view/hand.svg,assets/icons/transform/object.svg,assets/icons/transform/move.svg,assets/icons/transform/select.svg,assets/icons/transform/rotate.svg,assets/icons/transform/object-rotate.svg,assets/README.md,assets/icons/AUDIT.md,crates/ui/src/icons.rs,crates/ui/src/transform.rs,app/src/view_cluster.rs` — `03ff653`

- `[x]` **I2** a Basis document is framed: container, dictionary, typed tree, header and document
  Why: The owner, 2026-12-12: the Basis import starts with the file itself. All 57 samples
   frame with one container — BZ85, a block marker, a name dictionary and a typed field tree —
   and no crate reads it today: `crates/import` knows STL, glTF and the `.k3` project. Task I1
   wrote the grammar in `docs/domain/basis-file.md`; this is the reader everything else
   composes, and it must refuse an unframed type instead of guessing, the way K26 forced for
   `.k3`.
  Shape: A `crates/import/src/basis` module with the container (magic, raw and zlib blocks, the
   trailing-byte note), the dictionary, the nine field types with a bound on every count and
   length, the header (Version, Thumbnail, Article Name/Code/FurnType/FileType) and the
   document skeleton (VersionMajor/Minor, FurnList, Model, ModelParams, Camera, with Undo
   skipped). The file type is read from `FileType`, never the extension: one `Format::Basis`
   carrying the kind, or three formats — decided in the first commit. Tests build their own
   small blocks in memory, because a paid sample is not checked in, and a corrupt block, an
   unknown field type, a bad zlib stream and a trailing tail each get a test.
  Done: A synthetic model, hardware and fragment each frame to a typed tree with their header
   and document names; a truncated block, an unknown field type, a bad zlib stream and a file
   with no BZ85 are readable errors naming the offset; a FileType of 3 in a file named `.b3d`
   is read as a fragment; the tail after a zlib stream is reported and kept; `cargo test -p
   import` and clippy are green.
  `files: crates/import/src/lib.rs,crates/import/src,crates/import/src/k3/mod.rs,docs/research/fr3d` — `a6d4494`

- `[x]` **P32** a test run stops paying for two wall-clock probes and twenty-one empty doctest targets
  Why: Measured on this 16-core machine, 2026-12-12: a warm `cargo test --workspace` is 33 s,
   and the time is two probes and a build step rather than the thousand tests.
   `a_click_costs_the_objects_and_not_their_triangles` and
   `an_edit_costs_the_walk_of_the_tree_and_not_the_vertices` cost 13.6 s of CPU (7.3 s and 6.3
   s of it), because each evaluates a field of 500 / 2 000 / 5 000 spheres through the real
   kernel and then compares wall-clock thresholds; every other test of the app binary together
   is under 1 s. Their neighbour `an_edit_uploads_one_drawable_and_not_the_scene` is already
   `#[ignore]`d for exactly this reason. Separately the same command builds and links a doctest
   binary for each of 22 crates, of which 21 run no test at all and `state-contract` runs the
   one example in `lib.rs`: after a change that reaches the graph that linking is 98 s of gate
   time, measured while filing this entry.
  Shape: The two probes leave `cargo test` and keep their numbers: both take an `#[ignore]`
   like their uploader sibling, so `cargo test -p z3l --bin z3l -- --ignored` runs them, and
   `docs/performance.md` says so beside the table that cites them. The guard X56 actually needs
   is machine-independent — the test-only `VERTICES_TRANSFORMED` counter — so a cheap test over
   200 objects moves one ball and still asserts that the walk reads boxes and never vertices,
   that every ball stays drawn and that the box followed; nothing else about the probes
   changes. The gate test step takes `--lib --tests`, and a second step runs `cargo test -p
   state-contract --doc` for the only Rust doctest in the workspace, with a comment above
   `CI_STEPS` saying that a crate which gains one names itself there.
  Done: `cargo test -p app --bin z3l` (the app binary) runs in 4.3 s instead of 8.4 s and the
   gate test step in 15 s instead of 33 s on a warm tree; the two probes still run under
   `--ignored` and print their numbers, and the app binary still fails when an edit transforms
   a vertex; the gate links one doctest target instead of 22 and still runs the one real
   example — 98 s of linking for a changed graph became 0.13 s; `docs/performance.md` and
   `AGENTS.md` section 6 say how both run now; `cargo xtask ci` is green.
  `files: app/src/scene_build.rs,xtask/src/main.rs,docs/performance.md,AGENTS.md` — `5d9f90a`

- `[x]` **U153** the five transform modes move into the bottom toolbar, and the axis picker stands beside them
  Why: The owner, 2026-12-11: the five transform modes are words in the header's right cluster,
   where the band already fills the narrowest window, and the tools a maker reaches for with
   the hand are at the top of the screen while the scene and the view controls are at the
   bottom. The bottom toolbar is where a 3D editor keeps its transform tools, and the axis
   picker belongs beside them rather than in a corner of its own.
  Shape: The five mode cells — Select, Move, Object move, Rotate, Object turn — leave the
   header and become cells of the floating view cluster at the bottom: one icon each, the word
   in the hover and the key on the cell, the armed one lit as the navigation buttons already
   are (the icons are the second task, this one only moves the band and gives each cell a
   face). The header keeps its tabs and its right-hand actions. The orientation picker of U152
   stands to the left of the cluster, one small floating surface in the same row, and it exists
   only while the free move or the free turn is armed: the object move's axes are the document
   rule's and it draws no picker. The cluster's own buttons and popovers keep their places, and
   the switch that hides the parked tools is the existing one.
  Done: The header draws no mode cells; the bottom cluster draws the five with an icon, a hover
   word and its key, and pressing one arms that mode; the picker stands to the left of the
   cluster and appears only for the free move and the free turn, in one band with them at every
   window width; a frame test presses each cell in the new place and reads the shell's mode,
   and the narrowest window still fits the cluster and the picker without clipping; cargo xtask
   ci is green.
  `files: app/src/header.rs,app/src/view_cluster.rs,crates/ui/src/transform.rs,crates/ui/src/inventory.rs,crates/ui/src/icons.rs,crates/text/src/messages.rs,app/src/frame_tests.rs` — `f06a006`

- `[x]` **U152** the gizmo answers in the object's own axes, and one switch chooses global or local
  Why: The owner, 2026-12-11: as in Blender, the transform gizmo must answer in the object's
   own axes. A cube turned by N degrees keeps world-aligned handles today, so a maker who wants
   to slide it along its own face has no handle for that direction and no way to say which
   frame they mean. ADR 0027 fixed the turn's rings to the world on purpose, and
   model::MoveAxis is a world axis, so this is a decision to make rather than a bug.
  Shape: The document already stores each node's own frame: a `Placement` is a translation and
   a unit quaternion relative to the parent, and `Project::world_placement` composes the chain,
   so the body's axes are derived and nothing new is written to the document (Blender's *Local*
   orientation is the same object space, and its «reset / move the local axis» delta transforms
   are the part we do not need). Local means the world rotation of the selection's anchor — the
   node the gizmo stands on, the primary of a multi-selection — so a turned body's handles lean
   with it and the turn's rings become its own axes (amending ADR 0027). The travel, the
   preview, the exact-distance fields and the one release read the same frame: a drag along a
   local axis proposes a world delta along that axis, which commit_translation already converts
   per target. The switch is one value of the window beside the five transform modes, and it is
   drawn by the first task that moves those modes into the bottom toolbar (U153): the picker
   stands to the left of that bar, and it is offered for the free move and the free turn only —
   the object move's axes are the document's rule's. What has to be decided before the first
   edit is how far the frame reaches into those rules: the move rule answers a world MoveAxis
   (planes, faces, the floor), so either it learns to resolve along a rotated direction or the
   object move keeps its world axes; plan/questions.md holds the case.
  Done: With the switch on local, a cube turned 30° about Z draws its handles on its own axes
   and a drag along one moves it along that axis while the document stays rigid; the rings turn
   about the body's own axes; the switch is one value the window holds, drawn beside the mode
   cells, reachable by a key and by the node menu, and remembered per workspace; a frame test
   turns a cube, switches the orientation, drags one handle and asserts the world placement,
   and the same with the global frame; the ADR records what the object move's rule does in the
   local frame and ADR 0027 is amended; cargo xtask ci is green.
  `files: app/src/gizmo_math.rs,app/src/translate_gizmo.rs,app/src/rotate_gizmo.rs,app/src/document.rs,app/src/header.rs,crates/model/src/project/move_query.rs,crates/ui/src/inventory.rs,crates/ui/src/transform.rs,app/src/frame_tests.rs,docs/decisions` — `6c66a30`

- `[x]` **I1** the Basis-Mebelshchik formats are measured to the end, the mounting information inside a hardware fragment included
  Why: The owner, 2026-12-12: the Basis-Mebelshchik import must be a full one, like the K3
   import, over every format the program writes. A downloaded hardware set is a fragment — a
   mesh that carries the meta-information saying how the fitting is mounted (the planes it is
   screwed to, the contours it is cut by, the axes it is drilled by) — and a scene is a whole
   furniture document. H2 measured one fragment's container, its field tree and its four meshes
   and stopped there: the mounting information, the layout of a set as it is downloaded and the
   scene format are unmeasured, so crates/import can read a mesh and nothing else of it, and
   the catalogue cannot hold what a set states.
  Shape: Three families measured, one document. The samples are the owner's own, in the
   gitignored local/basis — 32 fragments (.fr3d), the .f3d family and the .b3d family, whose
   roles the research names instead of assuming; a script beside the document prints a file's
   field tree, its meshes, its planes and its contours. Inside a fragment: the fields H2 left
   as Type, BazisFlags, Params and GrooveParams read as what they are — the mounting planes,
   the cutout contours and the drilling axes — in the words a catalogue record (ADR 0149) and a
   panel's machining (ADR 0150) use. The layout of a library set as it is downloaded: its
   files, its index and its thumbnails. The scene format: the tree, the panels, the materials
   and the hardware placements it holds. The Russian account and the evidence go to
   docs/research/basis/, the English source of truth to docs/domain/basis-file.md, and
   docs/domain/fr3d-file.md folds into it. No code in crates/import and no sample in the tree:
   a fragment from a paid library is not ours to check in. The importer's tasks are filed from
   this note.
  Done: Every format the program writes has its grammar written in docs/domain/basis-file.md
   and checked against at least one sample by the script, which reproduces one fragment's
   meshes, its mounting planes and its cutout contours, and one scene's tree and panels; the
   layout of a downloaded set is named file by file, its index and its thumbnails included; the
   mounting information is described in the words the catalogue and a panel's machining need,
   with each unproven field refused rather than guessed; every open question has an owner
   answer in the note or in plan/questions.md, and the importer's tasks with their files: hints
   are filed; cargo xtask ci is green.
  `files: docs/research/basis,docs/domain/basis-file.md,docs/research/fr3d,plan/notes` — `bcba199`

- `[x]` **H2** the Basis-Mebelshchik furniture file is measured and documented, so a workshop's own hardware can be read
  Why: A workshop that built its furniture in Basis-Mebelshchik owns .fr3d files, and neither
   the program nor its library is available to re-export one; the grammar was measured from one
   file and would be lost in a scratch folder.
  Shape: A Russian research document under docs/research/fr3d with the container, field tree,
   TriData, Contour and the sample's tree; the Python reader/exporter beside it; and
   docs/domain/fr3d-file.md in English as the source of truth. No code in crates/import and no
   .fr3d fixture in the tree: the source is a commercial library item, not ours to check in.
  Done: The measured grammar, the decoded sample and the open questions are written down; the
   reader reproduces the four meshes, two rail profiles, two cutouts and four drills; cargo
   xtask plan is green.
  `files: docs/research,docs/domain` — `e2b26db`

- `[x]` **K26** a K3 8.0 project reads, and no rule is keyed to a version
  Why: The owner, 2026-12-11: 81_1.k3 (8.0.1093.25324, 28 395 796 B, a kitchen) and 80_7.k3
   (the same build, 1 883 576 B, one wardrobe) are refused with "section 6 holds no run of mesh
   records that frames from any offset", while 7.4 and 7.6 projects read. Measured on both 8.0
   files: every string in the file is UTF-16LE and its length byte counts characters, not
   bytes, so no chunk name is found (chunk names, descriptions, element names and text records
   alike); the chunk list is the same names plus a material and colour family; and a mesh
   record still opens with u16 nv/ne/nf/nc, a code with its high bit set and a zero reserved
   word, still stores f64 vertices, u16 edges, i16 sides and f32 angles, but its tail is a
   different, self-describing structure, so the 7.4/7.6 tail table cannot frame a single
   record. The owner requires every K3 version to import, with no rule keyed to a sample or to
   a version number.
  Shape: Two rules replace two assumptions. First, a string is read by its bytes: a run whose
   odd bytes are zero is UTF-16LE and one whose bytes are ASCII or Cyrillic is CP1251, with the
   same length rule for both, and chunk names, descriptions and text records all go through it.
   Second, a mesh record is framed from what it states rather than from a table of known tails:
   a 7.x record types its tail and an 8.x one states its two arrays by count (and writes a
   two-byte lead before its side array), the pool is located by walking records whose length
   follows from their own counts and their tail, and the grammar that frames the whole block is
   the one the file chose; a tail this build cannot frame is a refusal naming the byte, never a
   guess. The version sentence stays in refusal text only. Fixtures: 80_7.k3 joins the
   checked-in set, 81_1.k3 sits in the gitignored local/k3 beside 72.k3, and the five existing
   fixtures keep every number docs/domain/k3-file.md records. The kitchen's scene tree is K27,
   where the panel container's trailing block is decoded.
  Done: 80_7.k3 imports its product, its 35 panels, its names and its sizes, and the numbers it
   produces are recorded in docs/domain/k3-file.md and checked by the gate; a chunk name, a
   description and a text record are read in CP1251 and in UTF-16LE through one rule proved by
   tests on the 7.6 fixtures and on the 8.0 pair; the geometry pool is located and framed for
   an 8.0 file, and a tail the build does not know is a sentence naming the byte rather than an
   empty pool; no rule selects a layout by version — one test reads a 7.4, a 7.6 and an 8.0
   project through the same path — and the five existing fixtures reproduce their recorded
   numbers unchanged. The kitchen sample's scene tree is K27: its panel containers write a
   trailing block the wardrobe's do not.
  `files: crates/import/src/k3` — `813fbcf`

- `[x]` **U151** a move and a turn land on the workspace's step, and Alt gives the exact hand
  Why: The owner, 2026-12-11: a turn writes a fractional angle and a move lands on coordinates
   nobody asked for, while the workspace should say what a hand lands on; both steps act on
   every move and every turn, zero means no step, and a key has to give the exact hand back for
   a precise place.
  Shape: Settings › Snapping gains two rows, both beside the move grid and the tolerance: «Шаг
   смещения» in millimetres and «Шаг угла поворота» in degrees, 0 meaning no step; they are the
   workspace's, so they cost no undo entry. model::MoveSettings carries the step and the move
   rule rounds the drag's delta to it, which is what the hard-wired 1 mm grid is today
   (GRID_MM); the free move stops being unsnapped, because a step is what a hand lands on and
   not a property of one tool. The turn keeps the hand's raw angle and quantises it for the
   preview, the rule and the write, so the ring clicks in steps while a contact may still stop
   it short; a panel's thickness is its own axis, so a stepped board still moves along it.
   Holding Alt turns both steps off for the gesture — the modifier the drawing tools already
   read to ignore the pointer's snaps — and the status bar says so while it is held. A number
   typed or dragged in the inspector stays exact: the maker's own number is never snapped (ADR
   0103, ADR 0146).
  Done: With 1 mm and 1° set, a carried board lands on whole millimetres and a ring turn on
   whole degrees; Alt held gives the same gesture in fractions, and the document stores what
   the hand made; 0 in either row gives today's hand back for both tools; a frame test drives
   each gesture with the steps on, with Alt held and with 0, and reads the document rather than
   the field; a settings.json without the two keys loads with the defaults and a value outside
   the range is clamped; the ADR (01xx amended, the step's own record with the 0-means-none
   rule and Alt) is written and docs/decisions/README.md lists it; cargo xtask ci is green.
  `files: crates/ui/src/settings.rs,crates/text/src/messages.rs,crates/model/src/project/move_query.rs,app/src/settings_store.rs,app/src/translate_gizmo.rs,app/src/rotate_gizmo.rs,app/src/document.rs,app/src/frame_tests.rs,docs/decisions` — `4456341`

- `[x]` **U137** a carried piece keeps its numbers live and loses the two gap rows
  Why: The owner, 2026-12-11: moving a furniture panel puts two fields, lower gap and upper
   gap, into the right card, which is useless, while the coordinates and the angles are what
   should change; and the default step of a move is a fraction of a millimetre, not the one
   millimetre asked for before.
  Shape: The inspector mirrors the armed tool's rows (ADR 0119), so a translate drag copies
   Distances::rows there as two gap fields while the scene already draws the same two numbers
   on their arrows. The carry keeps the card at the pointer and drops its inspector mirror:
   Document::tool_view answers no view for move_distances, and the placement card already
   re-reads the placement every frame, so a carried piece shows its own X, Y, Z and angles. The
   placement card's scrub gets a whole-millimetre step (speed 1.0, decimals 0), so one point of
   the drag is one millimetre, while a typed fraction is still read. ADR 0119 is amended: the
   mirror serves a tool that types a number, not a hand carrying a piece.
  Done: A frame test carries a panel along an axis and reads the card: no Low gap or High gap
   row is drawn in the inspector, and the X, Y and Z fields hold the piece's live coordinates
   on every frame; a one-point drag of an X field moves it 1 mm and the field prints whole
   millimetres; the ADR amendment is written and docs/decisions/README.md lists it; cargo xtask
   ci is green.
  `files: app/src/document.rs,crates/ui/src/placement_card.rs,crates/ui/src/tool_card.rs,app/src/frame_tests.rs,docs/decisions` — `89ecc6e`

- `[x]` **P31** the interface skills learn the state row inventory and the worst-case content check
  Why: The owner, 2026-12-11: the session applied the interface skills badly. It verified the
   panel card with the fixture's short word («Chipboard») and never with the real vocabulary,
   so a 90 pt overflow from a long material name reached the owner; it treated a mode as two
   independent lists of rows and added a read-only row that broke both the width and the
   height; and it invented a caption the section did not need. The skills named verification
   and the eyes-only checks but not the worst-case content, not the row inventory of a mode,
   and not the rule that a state switch changes controls in place.
  Shape: The ui-design skill gains three rules where the failure happened: the brief carries a
   row inventory for every state of the surface (which rows, which fact each edits, which are
   the same on both sides); an invariant says a mode switch changes controls in place, one row
   per fact, so neither the width nor the height moves, and no user string widens a row;
   verification names the worst-case content — the longest real material or node string, the
   narrowest panel, every state — because a picture of «Chipboard» proves nothing about «White
   melamine chipboard 18 mm». The review form gains a layout section (rows in place, no row
   over the column, no row that repeats a fact or is empty) and the eyes-only list asks for
   both states of a mode with the longest real value. The line budgets stay: the skill under
   200 lines, the reference under 150.
  Done: The skill and its checklist carry the three rules and the layout section; cargo xtask
   skills and cargo xtask ci are green; the owner's next UI task can cite them by line.
  `files: .pi/skills/ui-design/SKILL.md,.pi/skills/ui-design/references/checklist.md` — `c2f1a29`

- `[x]` **D8** a panel's thickness is authored directly as well as through its material, and the card is the mode
  Why: The owner's decision, 2026-12-04, refining the panel's authoring: a panel must be
   creatable **by thickness** as well as by material, because a board's thickness is the thing
   a workshop knows first — 16 mm of chipboard is a sentence before "which decor" is one, and a
   project converted from another program names a thickness and nothing else. Today the card
   shows thickness as information read from the material's record and offers no way to author
   it: `Panel::last_known_thickness` is written only by `panel.material.set`, and no command
   sets a thickness directly. The model is already the right shape — `Panel.material` is an
   `Option<ItemId>` and the thickness is stored beside it — so what is missing is the mode, its
   two commands, its field and the rules between the two.
  Shape: One truth, two ways to author it, and the two are exclusive by construction. A panel
   stores its thickness. It either names a material — and then the thickness is that record's,
   taken at the moment the material lands, exactly as today — or it names no material at all
   and its own thickness is the board. The owner's decision of 2026-12-04 is that the material
   is not kept when the maker authors a thickness: a panel written by thickness has `material =
   None`, and its card shows the board as «Плита 16 мм» — a sentence built from the thickness,
   not a catalogue record pretending to be one. So a disagreement between a stored thickness
   and a material's cannot exist, and neither a diagnostic nor a finding is needed for one. The
   commands follow that shape. `panel.thickness.set { panel, thickness, name }` writes the
   thickness, validated by the same bounds the constructor uses, and clears the material in the
   same write — one command, one undo entry, no state in which a panel carries both numbers.
   `panel.material.set` keeps its meaning: naming the board and taking its thickness. Because a
   panel without a material is already a legal panel (`Panel.material` is an `Option<ItemId>`),
   no schema field changes and no migration is needed; what changes is that the parts table and
   the panel card must say «Плита 16 мм» where a record was expected, and a report that prices
   a board must report a panel without a material as unpriced rather than as free. The owner's
   addition of 2026-12-11: the board by thickness also carries a material name the maker types.
   It is one text field, stored as the panel's `material.name` property — a text property in
   the existing bag, so the file layout does not move and no schema version changes — and
   `panel.thickness.set` writes it in the same command (`SYSTEM_MATERIAL_NAME` in the model),
   trimmed, empty meaning none. `panel.material.set` clears the property when a catalogue
   record lands. The card draws the name only on the «Толщина» position; the parts table and
   the order package print it where they print the material, falling back to «Плита 16 мм» when
   it is empty. The generic Properties section filters the system key out, exactly as it
   already filters the class. The card carries the mode as a two-position switch, «Материал |
   Толщина», in the place the thickness row lives now. On «Материал» the material row takes
   input and the name and thickness rows are the read-only values its record yields; on
   «Толщина» the name and thickness rows are editable and the record row is not drawn at all —
   there is no record to name — so both sides draw the same width and switching moves no edge
   (owner, 2026-12-11). The switch reads its position from the document: a panel with a
   material opens on «Материал», a panel without one opens on «Толщина», so a file imported by
   thickness opens in the state it was written in and the switch never invents a mode. The
   label is one `text` message with the millimetres as its argument, so the sentence is
   translated once. Both fields go through the shared scrub and the name through a text field,
   and the card draws the switch itself, so no new overlay host appears and `cargo xtask
   ui-rules` stays satisfied. The import half is K9's: a K3 board becomes a panel written by
   thickness with no material, and its card reads «Плита 16 мм» from the day it lands.
  Done: A test creates a panel with a material and reads an 18 mm thickness and a card in the
   «Материал» position, then writes 15.8 mm through `panel.thickness.set` and asserts five
   things: the panel is 15.8 mm, its material is `None`, its mesh and holes follow the new
   thickness, its `material.name` property holds the typed name, and its parts row shows that
   name or a board of 15.8 mm rather than a material — and that one undo entry takes the whole
   change back to the 18 mm panel with its material. A thickness outside the panel's bounds is
   refused naming the number's two ends and nothing is written; a name that is empty after
   trimming stores no property. Setting a material again returns the panel to the material's
   own thickness, clears the manual name and puts the card back on «Материал». A panel imported
   by thickness (K9) opens on «Толщина» with its name field and its number, and draws no record
   row and no board caption. The sheet and cost tables report a panel without a material as
   unpriced, not as free, and no finding is raised about a thickness disagreeing with a
   material. The Properties section does not list `material.name`. No schema version moves and
   every golden still loads. `cargo xtask ui-rules` is green, the card's two positions are told
   apart in one look and draw the same width, so switching moves no edge (the task's note says
   which run was used), and `cargo xtask ci` is green.
  `files: crates/engine/src/panel_cmds/panel.rs,crates/engine/src/diagnostics.rs,crates/model/src/panel/mod.rs,crates/model/src/project/panel_cmds.rs,crates/model/src/properties.rs,crates/ui/src/panel_card.rs,crates/ui/src/properties_card.rs,crates/ui/src/inventory.rs,crates/export/src,crates/text/src/messages.rs,crates/units/src/lib.rs,app/src/document.rs,app/src/status_bar.rs` — `390fc7d`

- `[x]` **U145** the panel card's frame: a folded transform, one left edge for labels, no sideways scroll and no filler
  Why: The owner, 2026-12-11: the Location/Rotation block must fold; the panel body needs air
   on its left edge; the field labels stand centred in their column instead of on its left
   edge; the body still scrolls sideways although Blender's properties never do; the Made and
   Resolved lines and the 'no machining/banding/fasteners/properties' sentences are filler; and
   the same kind of end is called a кромка in one section and a торец in another.
  Shape: The body scrolls vertically only (ScrollArea::vertical, a clipped row instead of a
   sideways bar), and the panel's inner margin gains four points on the left. form::labeled
   reserves the 96 pt column and draws the label into that rectangle with a left-to-right
   layout, so every word starts on the column's left edge. The placement card's two captions
   and their rows go inside one section('placement.transform', Transform, true), which folds
   like Blender's. The dimensions block loses MadeRow and the Resolved block (the thickness
   arrives as a field in D8), SectionBowedEdges becomes 'Изогнутые торцы' and NoBevelledEnds
   speaks of a straight end, not an edge. The empty-state sentences NoMachining, NoFastening,
   NoBanding, NoBevelledEnds and NoProperties are deleted: an empty list draws its add control
   and nothing else. No command, no document field, no new surface.
  Done: A headless test drags a long fake row into scroll_body and finds no horizontal bar and
   no sideways offset; form::tests asserts two labels' left edges equal the column's left; the
   placement section folds and hides both captions, and opens by default; the panel card draws
   no Made, Resolved, 'No machining', 'No banding', 'No fasteners', 'No properties' or 'no
   straight edge' sentence in either language; the card shots are looked at in both themes;
   cargo xtask ci is green.
  `files: app/src/side_panels.rs,crates/ui/src/form.rs,crates/ui/src/placement_card.rs,crates/ui/src/panel_card.rs,crates/ui/src/machining/mod.rs,crates/ui/src/machining/fasten.rs,crates/text/src/messages.rs,app/src/ui_shots.rs` — `dffd3c2`

- `[x]` **U144** the inspector reads like Blender's object tab: the name first, then Location and Rotation
  Why: The owner, 2026-12-11, with Blender's Object tab as the bar: the name belongs at the
   very top of the card, the coordinates must not carry a sentence saying what they are
   relative to, and the Place at world zero button is not wanted. U136 already gave the card
   one label column, a live name and no pivot caption; this is the reading order around it.
  Shape: One ui::name_field::NameField owns the name of the selected node: a full-width text
   box with no label, drawn by Editor::show_card before the placement card, written as it is
   typed inside one edit scope (U136's rule), and an empty name refused when the field is left
   with the document's name restored. The panel, container, object, camera and light cards stop
   drawing their own name and drop the draft fields and rename plumbing; node.rename already
   covers every kind, so no command is added. The placement card loses the parent sentence and
   the world-zero button: two short group captions, Location and Rotation, each over its X/Y/Z
   rows on the shared column. Place at world zero stays in the command registry and the node
   menus; only the card's button goes. Blender is the quality bar, not a specification: the
   group captions, the full-width field and the field-beside-label row are decomposed into our
   own choice, and the card keeps our theme, units and one number column.
  Done: A headless test selects a panel, an object, a container, a camera and a light and finds
   the name field above the first Location row on each; typing writes node.rename before the
   field is left and the run is one undo entry; an empty name is refused and the field shows
   the document's name; the card draws Location and Rotation and neither the parent sentence
   nor Place at world zero; the offscreen card matrix is looked at in both themes; cargo xtask
   ci is green.
  `files: crates/ui/src,app/src/ui_shots.rs,crates/text/src/messages.rs,app/src/frame_tests.rs` — `4002f00`

- `[x]` **U136** the inspector fits a furniture panel: one column of numbers, a live name and no filler
  Why: The owner, 2026-12-11: the right panel is 226 pt and a furniture panel's card does not
   fit it — plan/debt.md measures the widest rows at about 355 pt — the number boxes start at a
   different x on every row because each label is as wide as its word, the Name field has a
   Rename button beside it although the object card already commits a name when the field is
   left, and three sentences say nothing a maker can act on: the world-origin row under Place
   at world zero, the pivot caption and the pivot world row under the rotation fields, and the
   end-trim hint. A panel's read-only pivot card is a fourth.
  Shape: The floating panel keeps its geometry and grows to 300 pt, and the card stops being
   wider than it: every number row goes through one shared label column (a new
   ui::form::labeled, 96 pt, the scrub field beside it), the name becomes the card's head with
   no button and commits as it is typed inside one edit scope (losing focus ends the entry, an
   empty name is refused when the field is left), the world-zero button stays and the read-only
   world-origin row goes, the pivot card draws nothing for a panel and becomes one folded
   section for an authored pivot with no caption and no world row, and Message::EndTrimHint is
   deleted from both languages. Removing the Rename button is the owner's instruction; folding
   every section is a separate entry because the transform block must stay visible while a
   piece is carried. No command, no document field, no new dependency.
  Done: A headless test draws a panel card at 300 pt and finds the X, Y, Z, Length and Width
   boxes on one left edge through ui::form::labeled; typing into the name field writes
   panel.rename before the field loses focus and the typing run is one undo entry; the card
   draws no world-origin, pivot-caption or end-trim-hint text in either language, and a panel
   draws no pivot card; both languages read correctly and the offscreen inspector shot at 300
   pt is looked at; cargo xtask ci is green.
  `files: app/src/side_panels.rs,app/src/ui_shots.rs,crates/ui/src,crates/text/src/messages.rs,plan/map.md` — `75fe7cc`

- `[x]` **K25** a catalogue part is drawn at the size its matrix states
  Why: The owner's report, 2026-12-11: in 110.k3 the screws are gigantic. Measured: a K3 leaf's
   matrix is not always rigid — its columns carry the factor that fits a catalogue model into
   the shop's world. 110.k3 states 0.08201 on eight screws and 2.13828 on sixteen catalogue
   parts; 72.k3 and 3.k3 state 1000 on thirty-two fittings and 2.13828 on thirty-eight. The
   reader built its turn from the columns and normalized it, dropping the factor: a screw whose
   model is 90.31 x 90.31 x 387.96 mm was drawn at that size instead of 7.41 x 7.41 x 31.82 mm,
   and the 1000-scaled fittings were drawn 1000 times too small. The scaled group above a screw
   also exposed a second error: placement_of used the parent's scaled matrix transposed as its
   inverse, so the screw's world offset was multiplied by 0.082 squared.
  Shape: Split a leaf matrix into translation, proper turn and the length of each column in
   world_of; keep the scale out of the placement and bake it into the instance's vertices
   beside the mirror, in one pass (placed_mesh) for both a block and a parameter solid; make
   placement_of use the parent's unit turn, because every matrix is world and a child's offset
   is the rotation of the two world points' difference; refuse a matrix with no length on an
   axis. Unit tests: the scale and turn of a scaled matrix, a child under a scaled parent
   keeping its world distance, a triangle scaled per axis and mirrored with its winding.
   docs/domain/k3-file.md §From a matrix to a placement states the rule and the measured
   factors.
  Done: 110.k3's screws draw at 7.41 x 7.41 x 31.82 mm and 2.69 x 2.69 x 25.81 mm at their four
   corners instead of 90.31 x 387.96 and 32.74 x 314.66 mm, the 16 catalogue hinges at 16.98 x
   6.52 x 1.77 mm; 72.k3's and 3.k3's 1000-scaled fittings draw at 15 mm and 52 mm instead of
   0.015 and 0.052 mm; a scaled parent moves its children by their true world offset, not by
   the square of its scale; the three new tests fail without the change; the fixtures' plans do
   not move; cargo xtask ci is green.
  `files: crates/import/src/k3/plan.rs,docs/domain/k3-file.md,plan/notes` — `8c0d868`

- `[x]` **K24** a K3 7.4 project reads the tree its shop saved, and 110.k3 opens
  Why: The owner's report, 2026-12-11: 72.k3 (7.4.2295) imports with errors and not every part
   is in place, while 3.k3 (7.6.1289) — the same shop's re-save — imports; 110.k3 (7.4.2295) is
   refused outright. Measured: 72.k3's pool was begun at the first parameter record that
   announces a block, which left the three blocks the file writes before that record out of the
   prototype list. Every leaf then named a prototype three entries away: the reader accepted
   113 ambiguous leaves whose neighbouring block was contained in the board's box, four boards
   became containers because their blank read as a 1 mm strip, and the 43-root false tree it
   framed hid the file's real 22 roots. 110.k3 failed the same way and stopped the tree scan at
   a leaf whose id named prototype 9 instead of the block with code 0x800a.
  Shape: Begin the pool at the earliest announced block: keep the page candidate and prefer it
   when its own chain reaches a later descriptor-announced block, discard it when its chain
   stops before that block. Prove it with a pool test that inserts a parameter record between
   the first and second block of the cabinet fixture, and re-measure the owner's files: 72.k3
   and 3.k3 must hold the same 22 roots, 354 blocks, 369 prototypes, 1 963 mesh records, 2 011
   block leaves, 981 solids and 2 218 guides; 110.k3 must open as 34 blocks and one 7-child
   root.
  Done: 72.k3 and 3.k3 import the same tree (22 roots, 354 blocks, 369 prototypes, 1 963
   meshes, 2 011 block leaves, 981 solids, 2 218 guides); 72.k3 makes 160 panels with no
   unconverted container and no panel outside its blank's box, against 162 in the re-save whose
   two extra boards are the shop's own edit; 110.k3 imports 317 nodes (8 panels, 119 bodies, 64
   guides, one product) instead of a malformed-byte refusal; the pool test fails without the
   fix and passes with it; cargo xtask ci is green.
  `files: crates/import/src/k3/pool.rs,crates/import/src/k3/scene.rs,docs/domain/k3-file.md,plan/notes` — `dbf3579`

- `[x]` **K18** K18 a K3 import creates a kitchen in the time the file deserves
  Why: Measured 2026-12-10 on the owner's 72.k3 (6.9 MB, 7 868 objects): the reader takes 171
   ms and the conversion 433 ms, and creating the nodes takes 13.1 s in a release build — about
   1.7 ms per node, which is a JSON round trip and a command dispatch each. The import now runs
   a batch a frame so the window keeps drawing, but thirteen seconds of a person's time for one
   file is the number to fix.
  Shape: Measure one command first (mesh create, assembly create, panel create) and find what
   dominates: the plan's mesh copied into JSON, the command's own write, the undo entry, or the
   session's bookkeeping. Then take the biggest one: likely the mesh payload travels as JSON
   arrays instead of bytes, and a batch of creates could reach the document through one command
   rather than N. The number lands in docs/performance.md and in the plan's [perf] debt, with
   the import's own timing kept in a test.
  Done: Importing 72.k3 in a release build takes under a second of read, plan and node creation
   — measured in a release build and written in docs/performance.md §1.1, with the meshing the
   frame pays named apart from it (the owner's reading, 2026-12-11, plan/notes/K18.md); the
   commands the import uses are the same ones a person runs (no second path into the document);
   the cabinet import test and the app's test suite pass.
  `files: app/src/document.rs,crates/engine,docs/performance.md` — `338eda7`

- `[x]` **K19** a selection of thousands costs a frame, and the document is walked to find one node
  Why: The owner's report, 2026-12-10: after importing 72.k3 the window runs at one frame a
   second. Measured headless on the scene they saved (72.z3l, 7 868 nodes): a frame costs 5 ms
   with nothing selected and 745 ms with all of them selected, and the curve is quadratic in
   the selection (1 000 → 13 ms, 3 000 → 82 ms). The import selected every node it made; it now
   selects the top of what it made (K18), which answers the reported case, but a rubber-band
   over a kitchen still selects thousands, and every consumer of the selection asks the
   document per member while a project lookup is a walk of the tree: the card, the gizmo, the
   ribbon and the tree pay the whole document for every selected node.
  Shape: Make a document lookup cost a lookup and not a walk: Project keeps an id → parent
   index, kept by every insert, remove and move, so node(), container(), panel() and
   world_placement() answer in a hash and a short walk down the branch. Then go through what
   reads a selection on every frame and ask once where the answer is the same for everybody:
   the gizmo's groomed set, the ribbon's activity, the status bar's summary and the tree's
   rows. The measured curve goes into docs/performance.md beside the probe, which stays in the
   tree.
  Done: A frame of the imported 72.z3l with all 7 868 nodes selected costs under 50 ms in
   release where it costs 745 ms today, the probe that measures it lives in the tree, and
   docs/performance.md carries both numbers; cargo xtask ci is green.
  `files: crates/model/src/project,crates/ui/src,crates/ui/src/editor,app/src/document.rs,app/src/status_bar.rs` — `f0be403`

- `[x]` **K20** a K3 node is named by the index the file states, not by a size match
  Why: The owner's report, 2026-12-10: importing 72.k3 names the parts wrong. A side panel
   arrives as «Группа крепежа Саморез 4.0х16», the carcass as «Саморез 4,0х16», and a node the
   file names arrives as «Group 5156». Measured on both originals: the file states the name of
   every node as an index into the ElemName list — the group of the owner's screenshot carries
   CommonPos 755 and ElemName[755] is «Группа крепежа Саморез 4.0х16», the very name K3 draws
   for it — and 72.k3 and 3.k3 carry the same 73 chunks, so this is not a version difference.
   Our reader ignores CommonPos and pairs a name with a node by matching the two sizes
   (plan.rs, name_for/agrees), consuming each name once, which is the guess that swaps a screw
   line with a board and leaves the rest as Group N.
  Shape: Name a node by the index it carries: read CommonPos (and the index the leaf states)
   with the ElemName, XUnit, YUnit and ZUnit arrays, so a leaf's name is ElemName[CommonPos]
   and its size is that entry's three numbers, and keep the size matching only as the fallback
   the reader prints a sentence about. A node whose CommonPos names nothing keeps the shell's
   own name and says so in the log. Record the mapping in docs/domain/k3-file.md and prove it
   against both 7.4 and 7.6 fixtures.
  Done: Importing 72.k3 and 3.k3, every node the file names is named as K3 names it (the
   owner's «Группа крепежа Саморез 4.0х16» stays a fastening group and no board wears it), no
   node falls back to «Group N» unless its CommonPos names nothing, the sizes come from the
   same entry, and a test asserts the names of a named group, a board and a fastening line from
   each fixture; cargo xtask ci is green.
  `files: crates/import/src/k3/plan.rs,crates/import/src/k3/element.rs,docs/domain/k3-file.md` — `7b71685`

- `[x]` **X152** a K3 7.4 board is its blank and its strips are bands on it
  Why: The owner's report, 2026-12-10: 72.k3 opens but many panels stand in the wrong place and
   some edge strips arrive as bodies of their own. Measured: the board's blank was taken as the
   first part of its solid that read as a plank, so on 24 boards a strip (1 to 4 mm) became the
   panel, and the room sample writes the blank's part byte as 14 where the cabinet writes 1. A
   leaf's prototype was also resolved by its code alone, which two prototypes can share, so 591
   leaves named the neighbour of the block they meant.
  Shape: Choose the blank by the file's own word when it states one and by volume otherwise (a
   strip is a sliver of the blank), treat every other part of the board's solid as a band and
   count the strip that names no edge, and prove a block leaf by the box it states as well as
   by its code — the box must hold the block's own surface.
  Done: 72.k3 imports 155 panels carrying 320 bands with no panel outside its blank's box, the
   room sample keeps its 86 panels and 116 strips, the cabinet keeps its 7 and 12, and a leaf
   whose box is not its block's is refused by a sentence.
  `files: crates/import/src/k3/plan.rs,crates/import/src/k3/scene.rs,docs/domain/k3-file.md` — `8ab1602`

- `[x]` **K12** a K3 project is read by the version its own title states, or refused by that name
  Why: The owner's report, 2026-12-04: `/home/alx/Downloads/Telegram Desktop/72.k3` would not
   import. It is not a defect in the reader but a second dialect: its own title says `Система
   "K3-Mebel PKM" Версия 7.4.2295 30 июля 2020г.`, and every number this build was measured on
   comes from 7.6.1289 (1 June 2021). Measured on that file: the container, the sections and
   the geometry all read — three pools of 64 blocks each with 242, 280 and 278 mesh records —
   but the tree does not: the root stream that satisfies "ends on the end of section six" holds
   43 nodes, and the placed instances name prototypes 268, 322 and 359 where 192 exist. So a
   7.4 project is refused today with the version named, which is honest and still useless to a
   shop that is one release behind.
  Shape: A version table read from the header's title — the only place K3 states its version,
   and it states it as a sentence, not a number — and one reader branch per layout it names.
   First the differential: the owner's 7.4 files (`72.k3`, `72_2.k3`, `110.k3`, `1517.k3`, all
   in his downloads folder) against the three 7.6 fixtures, changing one thing at a time, the
   way the format was decoded the first time: how a type-6 node's 184-byte suffix is framed in
   7.4, what its block index field is, how the root stream is laid out when it holds 43 nodes,
   and whether the pool's three blocks-per-pool are three pools or one split by tables. Only
   then the code: `k3/version.rs` reads the title and picks a layout; `pool`, `scene` and
   `plan` take the layout instead of assuming 7.6, so a second dialect is a second set of
   constants and one `match`, never a copy of the reader. A version the table does not hold is
   the sentence this task already produces, naming the title; a file whose title states nothing
   is read as 7.6 and refused by the framing if that is wrong.
  Done: `72.k3` (7.4.2295, 6.9 MB) imports as the kitchen its file draws: 43 roots, 3 024
   containers, 137 panels, 2 546 bodies — 579 of them built from the file's parameter records —
   and 2 218 guides, with every leaf proved by the code beside its prototype id or by the box a
   solid states. The three 7.6 fixtures and `1-74.k3` read unchanged, and a file whose geometry
   or tree cannot be framed is refused with the title it carries. What the conversion could not
   carry (22 board containers, 3 boards laid as boxes, 30 milling records) is counted in
   `Skipped`, logged one line per kind and added to the import sentence in the status bar;
   `docs/domain/k3-file.md` §Versions and §The geometry pool carry the measured numbers, and
   the open gaps are in `plan/debt.md`.
  `files: crates/import/src,docs/domain/k3-file.md,crates/import/tests/fixtures/k3` — `7b74a4a`

- `[x]` **K11** an imported board's bands and material come from the file's element list, and an unmapped material is a refusal
  Why: The owner's request, 2026-12-04. The K3 element list is decoded: `ElemName` is the list
   of a product's elements and `XUnit`, `YUnit`, `ZUnit` are its parallel sizes, where a panel
   appears as its blank (`Полотно панели`), then one `Кромка` entry per banded edge carrying
   that edge's length, then the named element (`Полка`, `Стойка`, `Дно`, `Крышка`, `Задняя
   стенка`, `Фасад 'Глухой'`) — with the band's material id and colour id as the product's own
   constants (7230 and 260 in the cabinet sample, `docs/domain/k3-file.md`). K9 imports the
   board, its outline, its thickness and its name; the bands fall to debt because our panel
   bands an outline *edge* and needs a catalogue record, while the file says only that an edge
   of a given length is banded. A converted cabinet without its bands is not the shop's
   cabinet: the parts table, the cost and the cutting list all read them.
  Shape: The element list is read once per import into a table of name, size and index, and a
   board's bands are recovered from the `Кромка` entries that follow its blank: each entry's
   length is matched to the panel's outline edges, and a length that names one edge bands it. A
   length that names none, or more than one, is a diagnostic naming the length and the panel —
   never a guess, never the longest edge by default — and a band whose edge is not on the
   outline leaves the edge unbanded with the diagnostic. The band is written through the
   panel's own banding record (`panel.edge_banding.set`) with the width from the panel's
   thickness, so the derived hole and the report read it like a hand-authored band. The file's
   material id is not ours: the workspace keeps a K3-to-catalogue map beside its profile, and
   an id with no entry leaves the edge unbanded, names the id in the diagnostic and files the
   unmet mapping as debt; the colour id is not read at all, because our band inks are the
   frame's. A panel whose element matched nothing in K9 stays an unbanded board whose name is
   its path.
  Done: A cabinet's shelf imports with the bands the file lists for it, each on the outline
   edge whose length matches, and the parts table's band column names the same edges. An edge
   whose length matches no outline edge is a diagnostic that names the length and the panel and
   imports the board unbanded. A material id with no entry in the workspace map leaves the edge
   unbanded and names the id, and the unmet mapping is written to `plan/debt.md`. The banded
   board round-trips through the scene file with its bands and their sources, the file's own
   element list is kept with the import so nothing of it is lost, and `cargo xtask ci` is
   green.
  `files: crates/import/src,docs/domain/k3-file.md,crates/engine/src/panel_cmds/banding.rs,app/src/settings_store.rs,crates/export/src/rows.rs` — `f7ef865`

- `[x]` **U132** a drilling line is built three ways: a free segment, a face's phantom with edge offsets, and a copy
  Why: The owner's three ways, 2026-12-08: (1) as an ordinary segment; (2) choose the plane — a
   face or an end — and a phantom perpendicular into the panel is built, then a move mode along
   that plane with the offsets from the edges, the segment's length equal to the main bore's
   depth; (3) copy a line, the copy following the hand. K3's own gesture is three points — the
   start of the ruler, a point on the axis and the end of the line — and its free fastener line
   is placed the same way; our tool takes two clicks and has no phantom, no offsets and no
   copy.
  Shape: One click on a surface names the plane and needs no question: the face under the
   pointer is a face or an end, the model knows which, and the phantom is that face's normal
   pointing into the material with the length of the main bore's depth. The move mode then
   carries the offsets from the two edges of that face on the plates, the arrows step them by
   one millimetre and Shift by thirty-two, and the response bore is drawn greyed on the panel
   behind so the joint is seen before the commit. The free segment stays for an angled hole,
   with a key that flips the direction, and a copy is a drag with Alt held: the copy follows
   the hand, Shift keeps it on the face's axes, and the plate carries the pitch from the
   original so a row of holes is a few clicks.
  Done: A frame test clicks a panel's end and asserts the phantom runs into the material along
   that end's normal with the main bore's depth, then moves it and asserts the offsets the card
   reports; a second click commits one undo entry. A test copies a line and asserts the copy is
   the same attributes at a new place, and that Shift keeps the copy's offset on the face's own
   axes.
  `files: app/src/drilling_gizmo.rs,crates/ui/src/drilling.rs,app/src/document.rs` — `45c4f7e`

- `[x]` **U135** a fastener row draws the record's model, not only the bores it names
  Why: The owner's question, 2026-12-09, after U134: «почему тело конфирмата не рисуется?» A
   fastener row derives its lines and the overlay drew their bores, but the record's model —
   the head, the neck and the threaded shank the catalogue carries — was never drawn: a part
   model is pictured by the scene only when it is placed as an Instance node, and a row is a
   treatment of the panel, not a node.
  Shape: The resolve hands the scene one model copy per fastener a row places: FasteningPart {
   host, item, world }, where world is the line's placed frame composed with the line's own
   frame in the part document, so the model's twist around the fastener is the file's. The
   scene builder draws each copy with the same collect_part walk an instance uses, under the
   host panel's id, so a hidden panel hides its fasteners and a click selects the board. The
   body is drawn like any bought part: the material hides the shank inside the panel and shows
   the head that stands proud of the end; a person who wants the whole screw uses the
   translucent or xray display. The bores stay in the derivation (the holes the shop drills)
   and no longer need the overlay's cylinders where the body is drawn.
  Done: A test places a fastener row and asserts the resolve carries one model copy per
   position, its frame putting the model's line where the bore is; the owner's own scene
   resolves two copies at 37 and 683 mm of the end; cargo xtask ci is green and plan/debt.md
   says what the picture still misses.
  `files: crates/engine/src/parts.rs,app/src/scene_build.rs,plan/debt.md` — `71022b1`

- `[x]` **U134** a fastener line places its fasteners: the positions, the bores and the picture
  Why: The owner's report, 2026-12-09: after adding «Конфирмат 7.0x50» to the end of an upright
   (scene.z3l, record 1-303, rect edge 1, whole span) nothing appeared. The row is stored and
   the inspector checks its fit, but MachiningKind::Fasten compiles to no effect, no code
   derives the run's positions from the record's layout rule, and the panel's holes come only
   from Drilling objects — so neither the fasteners nor their bores exist in the scene. The
   data is there: the record names edge-offset (two positions 37 mm from each end for an 18 mm
   board), Catalogue::fastener_positions answers them, and the record's part holds the line
   whose main bore is Ø5x30 and response Ø7x14.
  Shape: A panel's fastener row places its lines: the record's rule answers the positions along
   the anchored end from the host's thickness and the stretch, the record's part document read
   through the session's PartSource answers the line, and each position puts that line with its
   start on the end's face at mid-thickness and its main bore along the end's inward normal, so
   the response bore goes backwards into the panel behind. The lines join the resolve
   (Resolve::fastening) and Session::panel_holes, so the holes are the same derivation a
   hand-authored line takes; the viewport draws them in the drilling overlay as the cylinders
   the model's bores make. A row with no rule, no part, a changed hash or a contour end places
   nothing rather than guessing.
  Done: A test places a fastener line on a rect end and asserts its start on the face at
   mid-thickness, the main bore into the host and the response into the panel behind, and that
   the picture carries both cylinders; cargo xtask ci is green. What it does not do is stated
   in plan/debt.md: the card does not print the count and pitch, a contour end places nothing,
   and the fastener's own body is not drawn.
  `files: crates/engine/src/parts.rs,crates/engine/src/session.rs,crates/engine/src/drilling_cmds.rs,app/src/drilling_paint.rs,plan/debt.md` — `d89dcf7`

- `[x]` **X151** the fastener picker lists the whole directory instead of the fasteners
  Why: The owner's report, 2026-12-09: «Почему список выбора крепежа не фильтрует по типам? там
   всё в куче.» The fastener row's picker lists Catalogue::items(), the whole directory —
   boards, edges, tools and fasteners together — because its comment still says a fastener has
   no class to filter by. The directory has carried a fastener kind since the catalogue work
   (the starter's records are kind fastener, and the recipe package's confirmat and dowel are),
   so the picker can offer the fasteners and nothing of another kind.
  Shape: The picker offers the records of the kind the row already names, and while the row
   still holds its placeholder it offers the directory kind whose slug is fastener. A record
   the directory no longer carries keeps its id as the current choice and the sentence that
   says so, as a milling's cutter does. A directory that declares no fastener kind offers
   nothing and the row says why.
  Done: A test asserts the picker's choices are all of the fastener kind and that the starter's
   dowel is among them while no board, edge or tool is; cargo xtask ci is green.
  `files: crates/ui/src/machining/fasten.rs,crates/text/src/messages.rs` — `f69277f`

- `[x]` **X150** a fastener line is refused by the panel's class, though any panel may take one
  Why: The owner's report, 2026-12-09: «на панель не могу крепёж поставить? пишет Класс не
   допускает линию крепёжа... на стекло тоже можно поставить крепёж, тот же полкодержатель.
   Крепежей много разного вида. На любую панель можно поставить крепёж.» MachiningKind::Fasten
   is gated as Operation::Holes (crates/engine/src/class_rules.rs), and the board rows carry no
   H (10.10 and 10.11 C E, 10.12 C, 10.14 C), so the panel card's fasteners section says the
   class refuses it and panel.machining.add refuses the command. A fastener line is a fitting
   placed on the panel, not a cut the panel's own class admits: the fitting it names has a
   class of its own, and a shelf pin goes into glass as into a board.
  Shape: The panel's class gates the machining it does to itself — contour, banding, grooves,
   cup bores, mounting patterns, cutouts, holes — and does not gate a fastener line.
   operation_of answers Option<Operation>, Fasten is None, and the class gate of
   panel.machining.add/update/move and the card's add menu skip a kind with no operation. A
   class still refuses every cut it does not admit, and the fitting's own class and the
   inspector's findings still say what the line may hold.
  Done: A test adds a fastener line to the shelf classed 10.11 and to a glass shelf classed
   10.14 and both commands succeed; a cutout on the same shelf is still refused by its class;
   the card's add menu lists the fastener line for those classes; cargo xtask ci is green.
  `files: crates/engine/src/class_rules.rs,crates/engine/src/panel_cmds/machining.rs,crates/ui/src/machining/mod.rs,docs/domain/classes.md` — `af05ee1`

- `[x]` **X148** an axis that lies in a panel's surface is accepted and drills along it
  Why: Observed 2026-12-08 while reproducing X147: a mouth on a 700 x 500 x 18 board's top face
   and a second click elsewhere in that same face stores a segment and reports no error. The
   box test counts a ray that lies in a slab's own boundary plane as a crossing (box_span
   answers an entry of 0 with a zero step in that slab), and AxisPanel::material answers the
   distance along the axis inside that plane — 600 mm on the 700 mm shelf, not the 18 mm of
   material — so the command's checks cannot tell a crossing from a graze and the derived hole
   runs along the surface. The expectation is a refusal naming the panel, or that gesture
   reading as the face's normal; which of the two is the owner's decision.
  Done: A test places a segment whose axis lies in a board's top face and asserts the command
   refuses it with the panel named and writes nothing, and that the same axis one degree into
   the material still stores and drills the board.
  `files: crates/model/src/project/drilling_cmds.rs,crates/engine/src/drilling_cmds.rs` — `17276bc`

- `[x]` **U131** a drilling line is a segment with main and response bores, it draws and picks, and its machining is applied or removed
  Why: The owner's correction, 2026-12-08, after K10's drilling landed: «Отверстие не может
   начинаться внутри панели. Невозможно выделить/выбрать линию сверловки, чтобы переместить или
   изменить. Линию крепежа делаем как в К3: есть отрезок с началом и направлением, есть
   основное отверстие и ответное.» K3's own pages say the same: a drilling is a segment whose
   start and direction fix the axis and whose card names the main bore («как правило, в торце
   прикрепляемой панели») and the response one («в пласти смежной панели»); the holes are
   applied afterwards («Сверловку можно проставить только после установки крепежа»), «Сверловка
   изделия» applies them and «Удалить всю сверловку» removes them while the fastening stays;
   and an ordinary segment becomes a drilling line through «Назначить параметры сверловки». Our
   node is a placement with two positional bores, drawn only as cylinders, with no length, no
   body to pick and no applied state.
  Shape: The line becomes a segment: its placement, a length, a main bore and a response bore,
   and a drilled switch. It draws as a line with its mouth dot whenever it exists — pickable in
   screen space at the polyline radius and moved by the ordinary placement commands — and the
   cylinders draw only while the switch is on. drilling.apply and drilling.remove are the two
   buttons of the common panel: with a selection they act on it, with none on the whole open
   product, and removing leaves every line. The bores are named by role and the derivation
   decides the panel each one lands in — the main bore in the panel the axis enters through an
   end, the response in the panel it enters through a face — with a diagnostic when both
   crossings are of one kind. This reopens ADR 0272's "position, not role" and needs the
   owner's word before the schema moves.
  Done: A test authors a line with a main and a response bore and asserts the Ø5 lands in the
   end panel and the Ø7 in the face panel whichever way the axis is drawn; a line whose switch
   is off derives no hole and draws no cylinder, and drilling.apply then drilling.remove is one
   undo entry each with the lines left standing; a frame test picks a line by clicking its
   projection and moves it with the placement command.
  `files: crates/model/src/drilling.rs,crates/engine/src/drilling_cmds.rs,crates/ui/src/drilling.rs,app/src/drilling_paint.rs` — `e440f29`

- `[x]` **X149** a drilling draws nothing in the viewport: no axis, no bore
  Why: The owner's report, 2026-12-08: after a segment was authored, the viewport showed
   nothing of it — «я не вижу саму сверловку, ни линий нет, ни цилиндров, как в к3». Measured:
   Node::Drilling contributed empty bounds in app/src/scene_build.rs and a panel was evaluated
   with an empty drilling list, so the only traces of a hole were the tree row and the
   inspector's card. The shapes were already derivable: engine::drilled_holes answers the
   panel, the diameter and the depth of each bore, and only the distance from the mouth to the
   material was missing.
  Shape: app::drilling_paint builds one shape per segment with the frame — the position point,
   the unit axis and, per bore, its start, its length and its diameter — and strokes it in
   every view over the model: a filled strip between the two rings, a disc at each end and the
   four walls, so a bore reads as the cylinder the prior art draws. A segment the tree hides
   draws nothing. The ring and outline math moved out of the drill's pointer into that module,
   so the draft and the stored segment are one drawing.
  Done: A frame test opens the drilled scene and asserts one shape per segment with the bores
   the derivation answers — diameter, start from the mouth and depth, a through bore as long as
   its board. A painter test counts the axis, the four walls, the two discs and the strip's
   quads, and asserts the accent ink. An offscreen shot fitted to one bore writes
   target/ui-shots/drillings.png, which was looked at.
  `files: app/src/drilling_paint.rs,crates/engine/src/drilling_cmds.rs` — `f5f11aa`

- `[x]` **X147** the drill's axis cannot be locked, and a refused commit leaves the tool spent
  Why: The owner's report, 2026-12-08: the drill's line has no ortho and the tool card stays
   after a refusal. Measured: with the mouth on the board's top face, Shift over the same face
   answered the face point unchanged (two of the three coordinates differ from the mouth's),
   because Project::snap returns the measured face before the anchor lock runs, and the lock
   the resolver applies is the work plane's own two axes, which cannot name the Z a drill
   needs. Measured: a click that repeats the mouth is refused by the draft, and a refused
   drilling.create kept both points, so the next click reached DrillingDraft::push with a
   finished draft and changed nothing — the card sat there with no way on but Escape.
  Shape: The drill reads the hand's screen direction as a world direction through the camera's
   right and up, takes the nearest of X, Y and Z with the hand's sign, and lands the second
   click where the pointer's ray comes closest to that axis through the mouth. A refused commit
   drops the axis point and keeps the mouth and the card's numbers.
  Done: A frame test holds Shift over the board's top face and asserts the answered point keeps
   two of the mouth's coordinates, and that the stored axis is exactly the world axis the hand
   named and drills the board through. A frame test refuses a far bore with no panel behind the
   first and asserts the tool keeps its mouth, re-opens the axis and commits on the next click.
  `files: app/src/drilling_gizmo.rs,crates/ui/src/drilling.rs` — `002b03f`

- `[x]` **O39** a fastener drills through the line in its model, and its own switch gates it
  Why: The owner's decision, 2026-12-07: a fastener does not drill by itself. The line of
   drilling lives in the fastener's model (the part document, ADR 0149), that line drills, and
   the fastener's own switch — K3's «устанавливать крепеж без сверловки» — turns it off without
   deleting it, exactly as K3 does. ADR 0269 keeps its decision, the bore is the kernel's
   operation and the directory carries no drilling, but its consequence — a record with no
   model drills as well as one with a model, its diameters taken from the article numbers — is
   what this task replaces: today no model's line can drill, and the switch has nothing to
   gate.
  Shape: The part document's drilling line: a segment inside a model carries its drilling
   attributes the way the document's own segment does (K10) — a diameter and a depth per bore,
   a blank and a through flag — and the instance resolver turns it into a `Drilling` in the
   host's frame, one per placed instance, so `derive_holes` keeps clipping what it already
   clips. The fastener's placed node gets the switch — `drill: bool`, default true, stored on
   the node and not on the record, because it is a placement's decision and not a package's —
   with one command and one undo entry; off means the model's line yields no `Drilling` at all,
   and the inspector says the line is there and switched off rather than showing no line. A
   model whose line is malformed — a zero axis, a depth past the stack the axis crosses — is
   refused when the instance is placed, naming the model and the segment. ADR 0272 (written by
   K10) records the refinement this entry implements: the line is a document's, never a
   record's, so the seam of ADR 0269 holds — a kind, a property and a set hold no bore.
  Done: A test places one fastener whose model holds a line with a main bore and asserts the
   host panel derives one hole at the model's diameter, that toggling the switch off derives
   none and toggling it back derives one again, and that the same record placed twice drills
   two hosts at their own placements; a model with a zero axis is refused naming both.
   `docs/domain/technology.md` §1 and §4 say the line drills and the record does not, and
   `cargo xtask ci` is green.
  `files: crates/model/src/instance.rs,crates/mesh/src/lib.rs,crates/engine/src/object_cmds.rs,docs/domain/technology.md` — `f31a483`

- `[x]` **O38** a factory's blanks are its own numbers, and a drilling line names one
  Why: The owner's request, 2026-12-07: the same operation is drilled differently by different
   factories — one makes «наколка» with a Ø7 through-drilling bit 1 mm deep, another with Ø5;
   one puts the confirmat hole on a face at 7 mm, another at 8 — so a line of drilling had its
   properties retyped for every factory. A blank is a factory's name for one drilling: the tool
   it mounts and the numbers it drills by, chosen in one click. It belongs to the factory's own
   settings and not to the document: a scene file knows nothing about the shop that made it
   (ADR 0191), and the workshop's numbers already live in `standards.json`
   (`crates/model/src/profile.rs`, O2).
  Shape: A `blanks` section of the workshop standards: a list of named records, each a label
   the factory uses («Наколка», «Конфирмат 7×50»), the drill it mounts (a catalogue `ItemId`,
   with its diameter kept beside it so the blank reads without the park), a main diameter and
   depth, an optional response diameter and depth, and a through flag per bore — the blank is
   what spares the author the depth on a through hole, so a factory's through blank carries the
   flag and no number. Read with the profile and validated field by field with the sentence
   naming the field, the way `WorkshopProfile::validate` already refuses a number
   (`Standards::read_json`, O2). The drilling segment (K10) stores the reference and the
   numbers it resolved, so a blank the profile no longer holds is a diagnostic naming it and
   the segment still drills what it last resolved. `WorkshopProfile` is `Copy` and eight
   numbers today, so a blank list either joins `Standards` beside `profile` or the profile
   loses `Copy` — the task's first measurement, taken against its callers
   (`app/src/settings_store.rs`, `crates/engine/src/session.rs`). The card offers the list
   above its attributes, and choosing one writes the segment's numbers, its flags and its
   reference as one command with one undo entry.
  Done: A test reads a standards file holding two blanks and asserts each label, its drill and
   its numbers; a blank whose diameter is zero, whose label is empty or whose depth exceeds the
   board is refused naming the blank and the field, and nothing is written. The card offers the
   list, choosing one writes one undo entry, and the segment carries the reference. A segment
   whose blank the profile lost still drills its numbers and the report names the blank. `cargo
   xtask ci` is green.
  `files: crates/model/src/profile.rs,app/src/settings_store.rs,crates/ui/src/editor/cards.rs` — `f31a483`

- `[x]` **P29** a research note can be replaced, not only appended
  Why: The owner's decision, 2026-12-05: a note at its budget cannot be condensed, because
   `task note` only appends and `cargo xtask file` refuses `plan/notes/<ID>.md`; the budget is
   250 lines now, which buys a long task room but leaves a noisy note unfixable without a hand
   edit the rules forbid.
  Shape: One option on the verb that owns the file: `task note <ID> --replace --body …`
   rewrites `plan/notes/<ID>.md` through the same gate as the append, refusing a body that is
   empty or over budget, and keeping the append as the default. The heading the append adds
   when the file is new stays the replace's job too, so the two paths write one shape.
  Done: A test appends two sections to a note, replaces the file with one section, and reads
   one section back; an empty body, one over the budget and an id no task names are refused
   with nothing written; `cargo xtask ci` is green.
  `files: state-contract/src/cli/write.rs,state-contract/src/notes.rs` — `5a113ab`

- `[x]` **K10** a drilling object is authored the way K3 authors one: a segment names the axis and its attributes name the hole
  Why: The owner's request, 2026-12-04, and the answers that shaped it on 2026-12-07, taken
   from K3's own model: K3 has no free-standing hole. The maker draws a segment whose first
   point is the hole's centre and sets the drilling parameters on it — the axis is the
   segment's direction, and `FixHole = [h1],d1,[h2],d2,{x|y|z}` names a main bore of depth `h1`
   and diameter `d1` and a response bore in the neighbouring part, a zero length meaning that
   bore is not wanted (`docs/domain/k3-file.md` › Drilling as K3 authors it; K3 wiki
   `Сверловка`, `Расстановка крепежа и сверловки`). The owner settled what this task was open
   on: the segment stores the drilling's attributes the way K3 stores them — a diameter and a
   depth — and the two things we add to that are a factory's **blank** (O38) and the word for a
   bore whose depth is the panel's own thickness; the hole itself is never stored (ADR 0150
   stands), and a fastener does not drill by itself, since the line inside its model drills and
   the fastener's switch gates it. Neither half reopens ADR 0269: a bore is still the kernel's
   operation and the directory still carries no drilling — what is refined is where the line
   comes from, a segment in a document rather than a record's article numbers, and that
   refinement is ADR 0272, written here. Our document derives a hole from a drilling object
   that crosses a panel (O10), but the only thing that can cause one is a piece of hardware the
   catalogue holds, so a shop cannot drill «по месту», cannot place one bore by hand, and the
   manual drilling of an imported K3 project has nothing to become (K9).
  Shape: One node kind of its own — a drilling segment: a start point, an axis stored as a
   local direction, and the attributes K3 writes on a segment — a main bore's diameter and
   depth, and an optional response bore's diameter and depth, a zero depth meaning that bore is
   not wanted. The two additions are what a factory's line needs. First the blank: a `BlankId`
   (O38) stored beside the numbers it resolved, so a profile that lost the blank is a
   diagnostic and the segment still drills what it last resolved (the precedent a milling's
   lost cutter sets, `docs/domain/technology.md` §4). Second the word for a bore that has no
   depth: a through flag per bore, whose depth is the crossed panel's own thickness rather than
   a number the author types, so a 16 mm shelf and an 18 mm side on one axis drill their own
   depths, and a response bore through while the main one is blind is one card. The drill
   itself is never stored: it reaches the geometry through the blank or through the part
   document's line (O39), and when one is known the blind bore's cone is made with its point
   angle (`crates/catalog/src/view.rs`, O37); with none known the bore is the plain cylinder it
   is today. Holes stay derived, never stored: the panel the axis enters gets the main bore and
   the panel it leaves gets the response bore, both through `Project::holes` and the same
   `Drilling` O10 already resolves, so no panel-local coordinate enters the document. Commands,
   one undo entry each: create from two clicks — the segment's start and its end, drawn with
   the sketch's own point plates and the tool card's fields — `replace` and `remove`; the blank
   picker is O38's. A segment whose axis crosses no panel is refused in a sentence naming it; a
   depth deeper than the stack the axis crosses is refused naming both numbers; a fastener
   record with no catalogue entry leaves the bore as numbers and never invents one. The
   inspector lists the holes the segment produces, in the order the panels are crossed. The
   object is not a body: nothing is cut or booleaned, so a drilling never becomes a mesh and a
   boolean tool table never sees it. The drawn hole stays `plan/debt.md` `[mesh]`, which
   already accepts that a derived hole is not painted. The same family has a second half — a
   closed ring with a `Depth` attribute is a pocket, depth zero through — which is not this
   task and is named in the note.
  Done: A test creates one segment on a shelf's face with a main bore and a response bore and
   asserts that each of the two panels derives exactly one hole at the stated diameter and its
   own thickness, and that moving the segment 30 mm along the shelf moves both holes with it. A
   zero response depth yields one hole and not two, and a bore flagged through takes the
   crossed panel's thickness on a 16 mm and on an 18 mm board without a number being typed. An
   axis that misses every panel is refused naming the segment, and a depth deeper than the
   crossed stack is refused naming both numbers. A segment carrying a blank id its profile no
   longer holds still drills the numbers it stored and the report names the blank. The segment
   survives save/load and undo/redo as one object and one history entry, the inspector lists
   the holes it produces, and the scene file's schema bump deletes the previous loader in the
   same change (§4.5). ADR 0272 is written, `docs/decisions/README.md` lists it, and it says
   which consequence of 0269 it replaces and which decision it keeps;
   `docs/domain/technology.md` §4 says where a drilling's tool comes from, and `cargo xtask ci`
   is green.
  `files: crates/model/src/node.rs,crates/model/src/panel/hole.rs,crates/engine/src/object_cmds.rs,crates/engine/src/inspect.rs,crates/ui/src/inventory.rs,crates/model/src/project/query.rs` — `370b164`

- `[x]` **K16** a K3 carcass is the product's box, its skeleton of segments and dimensions is not objects, and a unit is proved by its block
  Why: The owner's report, 2026-12-08, on a 7.4 project (1.k3, build 7.4.1659): its boards
   arrive as meshes rather than panels, its carcass object arrives as a container holding 14
   guides and 7 opaque nodes, and the product above it is 1558 x 948.4 x 2856 mm where the file
   states 1200 x 600 x 2200. Three causes, measured: the reader proves a unit by the four-byte
   tag ff f2 ff 00 and this build writes 00 01 00 00 (72.k3 holds three spellings in one file);
   a group is never read as the product even when K3's own carcass object states the box, the
   matrix and the name; and the product's envelope then falls back to the top group's union
   box, which the dimension lines stretch. The owner's rule: the carcass's skeleton of segments
   and hidden dimensions is ignored, and only its box, its coordinate, its name and its
   attributes are taken.
  Shape: Prove a unit by its block: the u16 at +23 fits inside the prefix the framing already
   proved, the matrix at 25 + block ends in [0,0,0,1], and the children fill the node; the
   four-byte tag stays raw and untested. A group whose direct child is a unit of kind 66 is the
   product: the child states the envelope (its own box), the placement (its matrix) and the
   name (the element list's entry of that size, never a blank or a band); its children are
   counted as skipped and never created; the group's other children (boards, fixings) are
   planned under the product. A project with no carcass object - the cabinet - keeps the recipe
   path, and a project whose top node is not a group keeps the file's own box. The 7.4 sample
   joins the fixtures under a name of its own.
  Done: 1.k3 of 7.4.1659 imports as one product named by its element, 1200 x 600 x 2200 mm,
   holding two panels - the upright 2200 x 599.9 x 16.5 and the shelf 1183.5 x 599.9 x 16.5 -
   and no guide from the carcass's 14 segments; the 7.6 room's seven carcasses each become a
   product and its 86 boards stay panels; the cabinet's recipe product and the hinge and cube
   records do not move; a unit tagged 00 01 00 00 and one tagged ff f2 ff 00 read alike; cargo
   xtask ci is green.
  `files: crates/import/src/k3/scene.rs,crates/import/src/k3/plan.rs,crates/import/tests/fixtures/k3,docs/domain/k3-file.md` — `8fa4d4a`

- `[x]` **O37** the tools are their own section, and a drill is a class of tool
  Why: The owner's request, 2026-12-07: a factory drills its own way, and a drill is a tool a
   shop owns as surely as a blade or a bit. The park holds two classes only — `Saw` and
   `Router`, a closed trait list (ADR 0094) — and the starter package files the blade and the
   two bits in the folder «Profiles and cutters» (`crates/catalog/src/starter.rs`,
   `folders()`), so a drill can be neither named by a record nor filed where a shop looks for
   it. Without a `drill` kind the drilling segment (K10) cannot name the tool whose point angle
   turns a blind bore into a cylinder with a cone at its end, and a factory's blanks (O38) have
   no article to name.
  Shape: `Trait::Drill` joins the closed list and `ToolClass::Drill` joins
   `crates/catalog/src/view.rs`, answering a diameter and a point angle; the kind `drill`
   arrives with `diameter`, `cutting-length` and `point-angle` properties (the registry has no
   angle type: a `Number` row in a `degree` unit is the cheap shape and a `PropertyType::Angle`
   the clean one, decided by the first measurement); the folder row «Инструменты» (`tools`)
   replaces «Profiles and cutters» and files the blade, the bits and the drills under it; the
   starter package carries drills Ø3, Ø5, Ø7 and Ø8 at the common 118° point, one of them a
   through-drilling bit. A drill answers its diameter and `None` for `cut_width` and `radius`,
   because a bore's width is the operation's number and a drill follows no outline.
   `Catalogue::drill(id)` returns the class, the diameter, the cutting length and the point
   angle, and a diameter no drill in the park has is a sentence naming the diameter, never the
   nearest one. The park's `groove_cut` answer does not move.
  Done: A test loads the starter package and asserts three classes of tool, one drill's
   diameter and point angle read back, the blade, the bits and the drills filed in one `tools`
   folder, `drill(id)` naming each number, and a drill answering no `cut_width`; a drill whose
   point angle is outside its property's range is refused at load with the field named.
   `docs/domain/technology.md` §4 and `docs/domain/nomenclature.md` §4.2 name the section.
   `cargo xtask ci` is green.
  `files: crates/catalog/src/kind.rs,crates/catalog/src/view.rs,crates/catalog/src/starter.rs,docs/domain/technology.md,docs/domain/nomenclature.md` — `83f573b`

- `[x]` **P30** the K3-Mebel wiki corpus is checked in, read by one command and shipped by nothing
  Why: The owner's decision, 2026-12-05: the K3-Mebel wiki corpus is his own collection of
   public pages, taken from wiki.k3-mebel.ru and wikimacro.k3info.ru, and it must live in the
   project so no session, worktree or second machine depends on a folder beside the checkout.
   Measured: 806 pages, 4.1 MB, one JSON object per line, no licence stated by the publisher;
   the corpus sat in a separate repository and cargo xtask k3 found it only through
   K3_WIKI_PATH or a k3Wiki folder within six levels of the checkout.
  Shape: The cache is checked in at k3Wiki/k3_wiki_cache.jsonl with a README of our own that
   says what it is, where its pages came from and how to refresh it whole; the scraper stays
   outside the tree, because this repository is Rust only (§2). cargo xtask k3 is its only
   consumer and already looks in k3Wiki/, so no code changes. ATTRIBUTION.md gains the row §4.6
   requires, AGENTS.md §1 names the checked-in path and §4.6 records the carve-out, and ADR
   0271 is written because 4.1 MB of third-party text in a public history is not a reversible
   choice. The entry this raised in plan/questions.md leaves the file in the same change.
  Done: cargo xtask k3 searches the checked-in corpus with no environment variable and no
   folder outside the checkout; K3_WIKI_PATH and --path still point it elsewhere;
   ATTRIBUTION.md carries the row, docs/decisions/0271 is indexed, AGENTS.md §1 and §4.6 name
   the corpus and its rule, plan/questions.md no longer asks the question; cargo xtask ci is
   green.
  `files: k3Wiki,ATTRIBUTION.md,docs/decisions/0271-the-prior-art-corpus-is-checked-in-and-never-shipped.md,AGENTS.md` — `3167e25`

- `[x]` **X146** an orthographic zoom scales the frame and leaves the eye, so the axonometric view never slices the model
  Why: The owner's report, 2026-12-05, after X145 landed: 'ничего не изменилось. Проблема в
   режиме аксонометрии'. The axonometric view is orthographic, and there the defect is not the
   near plane's size but the eye's place: Camera::zoom scaled the orbit distance as well as the
   visible height, so zooming a parallel view walked the eye into the cabinet, and everything
   nearer than the near plane — the whole near half of the model — was clipped away. Rendered
   offscreen at 150x: the old rule draws an empty viewport, the new one draws the board. The
   eye also stayed inside the model for the picking rays and left the gizmo steps sized from a
   distance that no longer matched the picture.
  Shape: An orthographic zoom scales the visible height and leaves the eye where it stands,
   because a parallel image has no perspective and moving the eye can only move the clip
   planes; the distance keeps the value it had when the view became orthographic, and the
   height takes its own floor and cap (the cap is the widest frame the farthest perspective
   distance could show, so a view wound out to it still has a distance to switch to). A
   navigable orthographic view's volume also begins a kilometre behind the eye, so an eye a
   projection switch left inside the model still draws the near half; a pinned camera keeps its
   own planes, because a camera is a picture taken from a point. The four gizmo steps that used
   the orbit distance as 'how much the view shows' now read visible_height, the number both
   projections agree on (X120).
  Done: An orthographic zoom halves the height, leaves the eye and the distance untouched, and
   keeps a board between the eye and the target inside the volume at 10000x; a navigable
   orthographic view draws a point a kilometre behind its eye while a pinned camera rejects it;
   the two scene tests that assumed the distance followed the zoom and the app test that read
   the cap from the distance are updated; cargo xtask ci is green.
  `files: crates/scene/src/camera.rs,crates/scene/src/lib.rs,app/src/gizmo_math.rs,app/src/rotate_gizmo.rs,app/src/extrude_gizmo.rs,CHANGELOG.md` — `4e715bc`

- `[x]` **X145** the near plane is a thousandth of the view distance, so zooming in never slices the model
  Why: The owner's report, 2026-12-05, screenshot 'Screenshot from 2026-12-05 19-38-54.png':
   zoomed in on a cabinet, its front panels and shelves are sliced by an invisible plane just
   in front of the eye, so the interior shows through and a cut edge crosses the viewport.
   Measured: Camera stores 'near: 1.0' and 'far: MAX_DISTANCE_MM' (1e6) and never changes
   either; MIN_DISTANCE_MM is 10 mm and a pointer-anchored zoom slides the target across the
   view plane, so the eye can end up less than a millimetre from a panel face. Everything
   nearer than the 1 mm plane is clipped, and that is the slice.
  Shape: The near plane becomes a rule of the view rather than a constant: near = distance *
   1e-3, which is 10 µm at the 10 mm closest orbit, 0.1 mm when the eye is 100 mm out, 1.2 mm
   at the default 1200 mm and 1 mm for an authored camera at its 1000 mm placeholder. The far
   plane stays MAX_DISTANCE_MM: shrinking it with the distance would cut the rest of the scene
   off when a person zooms into one detail, and the depth buffer's precision depends on the
   near plane, not the far one. near and far stop being stored fields and become methods, so no
   constructor path can leave them stale; the renderer's depth bias is in depth units and
   follows the plane, so no shader changes. No ADR: the rule is one constant in module
   documentation and the change is reversible.
  Done: Camera::near() is distance * 1e-3 at the closest orbit, at the default distance and at
   the farthest one, and Camera::far() is still MAX_DISTANCE_MM; a point half a millimetre in
   front of the eye at MIN_DISTANCE_MM maps to a clip depth inside 0..1, which it does not
   today; the projection still maps the near plane to 0 and the far plane to 1, for both
   projections; cargo xtask ci is green.
  `files: crates/scene/src/camera.rs,crates/scene/src/lib.rs,CHANGELOG.md` — `5edc5c0`

- `[x]` **K14** a K3 project saved with a catalogue export is read by its own scene, and the tail after it is not the tree
  Why: The owner's report, 2026-12-05: «1.k3 там панели в разных сторонах». Measured on that
   file (788 762 B, SHA-256 05867ff7…4ffa, title 7.6.1289, 192 blocks, 721 meshes, 349
   elements, section 2 box 8973.7 x 1700 x 2700 mm): the reader returns the stream at 560 730 —
   six roots, twelve instances, no unit, a world box of 16..5750 mm — while the section's own
   nodes are a list of thirteen that ends exactly on the section end: a count of 6 at 504 523
   and six nodes (four type-7 units of 500 B with no children, two type-6 leaves) ending at 507
   033, then seven type-7 unit groups of 25-39 KB, each a product with 14-28 children, running
   507 033..726 176. So the roots the file states end in the middle of the section and the
   locator's rule ('the roots end on the end of section six') picks an inner stream instead.
   The research package's own locator refuses this file too ('scene root stream not found'),
   because it requires one stream to account for every validated instance and there are 254 of
   them in the section.
  `files: crates/import/src/k3/scene.rs,crates/import/tests/fixtures/k3,docs/domain/k3-file.md` — `4bc772d`

- `[x]` **K9** a K3 project opens in Z3L: its mesh objects as bodies, its boards as panels, its guides as paths
  Why: The owner's request, 2026-12-04: a maker arrives from K3-Mebel and cannot retype a
   cabinet. A K3 file is a binary project — project and scene data, the factory's defaults and
   the 3D objects as meshes — and a research package (2026-12-04, outside the tree; read into
   `plan/notes/K9.md`) establishes the grammar of the observed dialect, K3 7.6.1289, on three
   sample projects: the container and its eight sections, the geometry pool with an exact
   record length, the local half-edge topology, the mutual seams between sub-meshes, and the
   scene tree of node types 2, 6, 7 and 14 with world placements — 462 mesh records, 3502 faces
   and 64 instances recovered with every contour closed, every seam paired and every world box
   matching the file's own. What it does not decode is everything parametric: panel dimensions,
   machining, materials, names and UV. The tree already has the pieces a conversion needs:
   `crates/import` reads an STL or a glTF into `model::Mesh` (H1, ADR 0264),
   `object.mesh.create`, `panel.create` and `object.path.create` write every object this task
   can make, and the document keeps a tree of placements — so a converted project becomes a
   document that is edited, saved and undone like one, and not a viewer.
  Shape: Three layers, in this order. **The reader** already turns a project into bodies,
   placements and the element list; the rest is conversion. **A panel stays a panel.** A
   type-14 container is a board: its blank's own ring becomes our `Panel` outline, its smallest
   side the thickness, and every through hole inside that ring a `Contour` cutout in the panel
   frame; the element list names it (`Полка`, `Стойка`, `Дно`, `Крышка`, `Задняя стенка`,
   `Фасад`). Its material is the program's **plain board of that same thickness** (O36, the
   owner's decision of 2026-12-04: impersonal boards by thickness, outside the directory),
   because a panel's thickness is its material's and no command can set it otherwise; a
   thickness the built-in set does not carry is a diagnostic naming it, and the panel takes the
   nearest plain board. What our panel cannot hold yet — K3's milling, its end fasteners, its
   banded edges as geometry — is **ignored and counted**, never drawn as a mesh and never
   invented: a board never becomes sixteen triangles of nothing. A block that is not a board (a
   hinge, a handle, a rail) stays a body. **The tree is the tree.** A K3 group or panel
   container becomes a container in the document and its children live under it, so the nesting
   a maker sees in K3 is the nesting they see here; a group whose class is a product becomes
   our product (`product.create` with its envelope from the group's own box), a group inside
   one becomes a component (`assembly.create`), and the leaves hang under them in the order the
   file stores them. **A thing has the class the file says it is.** `FurnType` is the file's
   own furniture-type list (18 codes in the cabinet sample: `010000`, `010100`, …, `800800`),
   read with the element list and matched to our registry: a product group to `10.01` and its
   variants, a part to `10.10`/`10.11`/`10.12` by what the element list calls it, a front to
   `10.20`, a hinge to `50.02`, a handle to `50.04`. The mapping is one table in `k3/class.rs`
   with the K3 codes it knows and says so for the ones it does not: an unknown type leaves the
   node unclassified (the class registry's own `000000`) instead of guessing from a size. One
   edit scope in `app` still makes the whole import one undo entry, the created nodes are
   selected, and a part the reader could not place is a line in the status bar. **The panel
   step waits on O36** (the built-in plain boards), which is the catalogue stream's: until it
   lands, a board is imported as a body and `plan/debt.md` says why, and the tree and class
   layers land first because they need nothing from the directory.
  Done: `214.k3` imports as a document whose tree is the file's tree: the cabinet is one
   product carrying its `10.01` class and its envelope, its groups are containers nested as K3
   nests them, and under them the seven boards are **panels** — each with its own outline ring,
   its thickness and its name from the element list — while a hinge, a handle and a rail are
   bodies in their groups. A panel with a through hole carries it as a cutout (nothing is
   drilled through the board as a mesh hole); K3's milling and end fasteners are ignored and
   counted, and `plan/debt.md` names them in the same commit. Every imported panel's world box
   equals the box of the solid the file drew to 1 µm, every product's class is the one
   `FurnType` and the element list name, and a class the table does not hold leaves the node
   unclassified rather than guessed. The whole import is one undo entry whose undo removes the
   product and every node under it; the saved scene reopens with the same tree, the same panels
   and no diagnostic; and the three fixtures' body counts and world boxes are unchanged where
   they were proved before. `cargo xtask ci` is green.
  `files: crates/import/src/k3,app/src/document.rs,crates/engine/src/product_cmds.rs,crates/engine/src/node_cmds.rs,docs/domain/k3-file.md,plan/debt.md` — `e617821`

- `[x]` **O36** a workshop can always name a plain board by its thickness: the program ships an impersonal set of them
  Why: The owner's decision, 2026-12-04, on the question the K3 import raised: an imported
   board must become a panel (K9), and a panel's thickness comes from its *material's* record —
   `panel.create` takes a length and a width and resolves the thickness from the catalogue
   item, and `Panel::set_thickness` is crate-private in `model`, so no command can give a panel
   a thickness the catalogue does not carry. The starter directory holds an 18 mm chipboard and
   a 4 mm HDF, while a workshop's own project holds 16 mm boards and a 3 mm back: the cabinet
   sample has boards of 16 mm and a 3 mm back, and nothing in the directory names them. The
   owner's answer: the program ships a set of **plain boards by thickness** — chipboard 16, 18,
   …, HDF 3, fibreboard 4 — materials that live in the program and not in the directory, always
   available, used as a fallback or as the default material, impersonal: no decor, no price, no
   stock, named by what they are and how thick they are.
  Shape: A built-in record set in `catalog`, installed once and never edited: one row per
   (material, thickness) — chipboard 10/16/18/22/25 mm, MDF 10/16/18, HDF 3, fibreboard 4,
   plywood 4/6/8/10 — each a `NomenclatureItem` of the board kind with the thickness property,
   a slug like `chipboard-16`, and no decor, no price and no stock, so it can never be sold,
   priced, ordered or written to a package. The records travel in a reserved `ItemId` package
   of their own, so a workshop record and a built-in one can never collide, and
   `Catalogue::boards()` offers them after the directory's own boards, marked built-in so a
   card can say "plain board, 16 mm" and a list can put them last. The session takes them with
   the starter it already installs, so `panel.create` and every other command that resolves a
   material keeps working unchanged: a panel still stores one `ItemId`, and the file still
   holds nothing about them. A material id that names neither a workshop record nor a built-in
   one stays the diagnostic it is today, naming the id (ADR 0148): no substitution, no fallback
   by guessing. Then the import's own half: a K3 board's thickness picks the built-in board of
   exactly that thickness (a micrometre, not a rounded millimetre), and a thickness no built-in
   row names is a diagnostic that says so and leaves the panel on the nearest built-in board —
   the option the owner chose over leaving the board a mesh.
  Done: `Catalogue::boards()` of a fresh session lists the directory's boards and then the
   built-in plain ones in thickness order, and a test asserts the built-in set holds a
   chipboard of 16 mm and an HDF of 3 mm with no price, no decor and a reserved package id that
   no workshop package can take. A panel created with a built-in board is 16 mm thick and
   reports the board's own slug in the parts table, and a built-in board never appears in a
   price list, a stock overlay or an exported package. A K3 project's 16 mm board imports as a
   panel of the built-in 16 mm chipboard, and a 15.5 mm board imports on the nearest built-in
   row with a diagnostic naming the thickness it asked for. The scene file keeps the panel's
   `ItemId` and reopens with the same thickness on a machine whose directory is empty; `cargo
   xtask ci` is green.
  `files: crates/catalog/src/starter.rs,crates/catalog/src/catalogue.rs,crates/catalog/src/view.rs,crates/engine/src/session.rs,crates/model/src/ids.rs,app/src/settings_store.rs` — `5e80342`

- `[x]` **O35** a fastener is a bought record and a treatment of the panel it crosses, and the domain says where and how far
  Why: The owner's order of work, 2026-11-30: the directory waits until a domain is described,
   and its records follow the domain. Fasteners are the next domain, and they are half
   described today: the *act* exists — `MachiningKind::Fasten` carries a `Fastening { item,
   span }` over a panel, its positions come from the rule table `system-32-side`, and the holes
   are derived from the hardware the run names (O10) — while the *thing* has no class at all:
   `50.05` is a cam connector, a screw and a dowel are nothing, so no inspector finding, no
   report row and no refusal can say what a line of fasteners is. The pairing is what has to be
   decided with it: a fastener is never a body — it is a bought record plus a treatment of the
   panel it crosses — which is exactly where it parts company with fittings that may be
   instances.
  Shape: First the checklist, once, in `docs/domain/classes.md`, so the next domain repeats the
   procedure and not the discussion: a domain is described when (1) its classes carry the
   traits that are rules, (2) the commands that write it are one undo entry each, (3) the
   impossible is refused in words, (4) the reports that read it (parts, inspections, the order
   package) answer without guessing, and (5) its catalogue data — a kind, a property set, a
   starter record — is thin and comes last. Then the fastener domain itself: the class rows a
   screw, a dowel and a cam need, approved by the owner row by row, with the traits that are
   truly rules (a fastener is a fitting — bought, no machining on itself, hosted by a panel —
   its attachment is a face, an edge or an end, and the coming attachment trait of O31 says
   which); the refusals the editor owes — a screw longer than the stack it crosses, a dowel in
   a panel too thin, a fastener on a surface its class does not allow, a run whose pitch passes
   the panel's edge; and the report rows and sentence an inspector gives. No specification
   numbers in code: drill diameters, edge distances and pitches stay rule-table data a workshop
   overrides (ADR 0260). Only when the domain answers does the catalogue carry a kind, a
   property set and one record per fastener the starter ships.
  Done: `docs/domain/classes.md` holds the five-point checklist and the fastener rows the owner
   approved; a test places a line of fasteners through an 18 mm side and an 18 mm shelf, the
   holes are derived from the run (O10), and the order package lists the fasteners as fittings
   with their record and price; a screw longer than the stack it crosses is refused in a
   sentence naming the panels; a dowel in a panel too thin is refused; a fastener whose class
   forbids that surface is refused — by the attachment trait if it has landed, and the task
   says so in its note if it has not; a workshop's own rule table replaces the shipped pitch
   without a code change; `cargo xtask ci` is green.
  `files: docs/domain/classes.md,crates/model/src/class.rs,crates/model/src/panel/machining.rs,crates/engine/src/inspect.rs,crates/catalog/src/starter.rs,crates/export/src/rows.rs` — `2ff7c5b`

- `[x]` **X144** the hanging rail's host names a class the registry does not hold
  Why: The hanging rail's host is `10.02`, and no row of the registry carries that code:
   `20.06`'s row holds `ClassPrefix::of(1002, 4)` and `docs/domain/classes.md` writes `10.02`
   in its host cell, while the storage family holds `10.01` and `10.10`–`10.16`. `ClassRow`'s
   table check verifies a host prefix's width and not that a row carries it, so
   `ClassCode::is_hosted_in` answers false for every host and the rail is hosted nowhere.
   `20.03` the cornice names the same missing code. Expectation: the rail is hosted by the tall
   cabinet (`10.01.03`), which is the class the wardrobe's rail belongs to. Suspected cause:
   both rows were written against a type code the storage family lost when it took its present
   shape (ADR 0145).
  `files: crates/model/src/class.rs,docs/domain/classes.md` — `98bff1c`

- `[x]` **O14** insertion and a fastener line are designed operations
  Why: Inserting an item and adding a fastener line are gestures, not fields in a card.
  Shape: Two operations by .pi/skills/design-operation: the armed state machine, the preview,
   the cancel, one undo entry, the feedback budget and the cursor.
  Done: An item inserts from a query with a preview, and a fastener line is drawn, cancelled
   and committed as one entry each.
  `files: crates/ui/src/inventory.rs,crates/ui/src/panel_card.rs,app/src/draw_gizmo.rs` — `ac1f444`

- `[x]` **W2** every boolean operation applies to a mesh body, and an imported body becomes the application's own welded mesh
  Why: Owner's rule, 2026-11-28: booleans are forbidden over a panel and allowed over a
   primitive and a mesh alike — an imported body is the application's own mesh, not a foreign
   attachment. Today `is_solid_body` (`crates/engine/src/object_cmds.rs`) and `is_body`
   (`crates/ui/src/editor/boolean.rs`) accept only `Constructive` and `Primitive`, so pressing
   Subtract on an imported hinge writes nothing, and a hinge picked as the cutter silently
   leaves the arm. The kernel port can build a body only by extruding a `Profile`, so no mesh
   can enter a boolean at all; and an STL writes every corner once per facet, so its shell is
   not closed even before the kernel sees it, which is why the vertices have to be welded under
   a declared tolerance (ADR 0197, ADR 0208, ADR 0264).
  Shape: A mesh is a body in the kernel and in the document, so every boolean operation applies
   to it; a panel is not a body and never joins the arm. (1) The reader welds: vertices that
   agree inside one declared tolerance are one vertex, so a facet soup whose corners disagree
   by micrometres becomes the closed shell the kernel needs, and the reader reports how many it
   joined. The tolerance is a workspace setting in a new *File import* section of
   `ui::settings` (persisted by `app/src/settings_store.rs`, clamped on read), because how far
   a supplier's file may be out is a workshop's answer and not the document's. (2) The kernel
   port gains a body from a mesh (`Kernel::body_from_mesh(&Mesh, &Frame)`), and `kernel-truck`
   builds the shell from the triangles: a shell that is still open after the weld is a typed
   refusal naming the count of open edges, never an empty body the frame draws as nothing. (3)
   A mesh's boolean **history lives in the session**, not in the document: `object.boolean.set`
   evaluates the operation once, the result becomes a new `MeshAsset` (copy on write, as every
   mesh edit already is), and the session keeps the step list for the tab — undo, redo, the
   preview while the arm runs, and the card's readout. The document stores the baked mesh, so a
   reopened scene holds the result and no history, and no schema number moves. The step's
   frozen tool may be a mesh, a primitive or a drawn body, so all three kinds cut and are cut.
   (4) The document's and the interface's own body test accepts `Geometry::Mesh`, and the arm's
   sentence names meshes beside constructive bodies — a panel is refused in words instead of a
   cell that appears to work.
  Done: A supplier's hinge STL imports as one welded mesh body and a difference with a drawn
   body cuts it, as one undo entry; union and intersection of two meshes each leave one body; a
   mesh is a cutter for a drawn body and for another mesh, and a drawn body is a cutter for a
   mesh; a soup whose corners disagree by 2 µm welds into the closed shell the kernel takes
   once the workspace's *File import* tolerance is 2 µm or more, and one whose shell stays open
   is a refusal naming the count of open edges; the tolerance is edited in the settings,
   clamped to its range, and a scene saved and reopened by another build holds the cut mesh
   without its history; undo takes one operation off at a time on a mesh, exactly as on a
   constructive body; a panel is refused in words and the same sentence names a body and a
   mesh; `cargo xtask ci` is green.
  `files: crates/kernel/src/lib.rs,crates/kernel-truck/src,crates/model/src/object.rs,crates/param/src/constructive.rs,crates/engine/src/object_cmds.rs,crates/import/src,crates/ui/src/settings.rs,app/src/settings_store.rs` — `7d29dee`

- `[x]` **U130** a mesh answers its own places, so a maker snaps to its nodes and edges
  Why: Owner's report, 2026-11-28, on an imported supplier's hinge: a maker cannot catch a
   mesh's own nodes — «Добавить задачу создать привязку к узлам. сейчас этого нет и я не могу
   привязаться к узлам сетки». `Project::snap_marks` files `Geometry::Mesh` as its bound box
   and nothing else (`crates/model/src/project/snap.rs`, `object`), because U120's rule was
   that a baked mesh keeps no parameters. A box around a hinge puts eight corners in the air
   and offers neither a corner of the part nor an edge to line a panel up with, and an imported
   body is now a first-class body (W2), so the one answer that matters — where does this
   hinge's material actually stand — is missing exactly where the maker looks.
  Shape: A mesh answers its own places, derived once from its triangles and shared the way its
   asset is. Every vertex is a `Corner`; every triangle edge files its `Midpoint` and an `Edge`
   candidate; a triangle files a point on its face, so a face candidate is the centroid of a
   triangle rather than of a box. The candidate set is derived in the node's world frame from
   the asset's own hash, so two doors that carry one hinge derive it once and a moved node
   re-frames it without re-reading a vertex, and the set is cached by `(hash, revision,
   session)` beside the evaluation cache. A body with more marks than the workspace's budget
   answers the ones the pointer's ray can see: the candidates are filtered by the same depth
   and facing test the frame's picking uses, and a mesh past the budget keeps its box beside
   the visible fraction, saying so in the status bar rather than going silent. The vertex and
   triangle indices are the mesh's own, so the answer is a reference a later command can name
   (the by-points board, W2's cutter, a future vertex edit) and never an index into a rebuilt
   list.
  Done: Tests: a snap over an imported STL's vertex captures that vertex with the `Corner` kind
   and one over its edge midpoint captures `Midpoint`; pointing at the air beside the body
   captures nothing of it, and no box corner is offered anywhere on a body whose box is larger
   than its material; a hinge carried by two doors derives its marks once per session (counted,
   not timed); a 100 000-vertex mesh answers the visible corners of one frame inside the frame
   budget and still lands on a vertex; the ruler and the by-points board both land on a mesh
   vertex in a frame test; `cargo xtask ci` is green.
  `files: crates/model/src/project/snap.rs,crates/model/src/mesh.rs,app/src/scene_snap.rs,app/src/frame_tests.rs` — `1c2ac8d`

- `[x]` **H1** an imported 3D model becomes a mesh asset, so a hardware model is authored once
  Why: A supplier ships a hinge as a triangle mesh, and nothing in the tree can bring one into
   a document, so no part document can carry a real hinge (ADR 0149, ADR 0208).
  Shape: A new `crates/import` beside `export` reads STL (ascii and binary) and glTF (`.glb`)
   into `model::Mesh`; units and the up axis are normalised once at import; the result is
   stored as a content-addressed asset in the scene container (K7); one object node per
   imported mesh, one undo entry, and a hostile or missing file is a sentence in the status
   bar. A `PickMode::Model` joins the shell's one file-dialog owner.
  Done: A supplier STL of a hinge imports into a part document as one object, the asset is
   stored once by its hash, and a binary and an ascii STL of the same model import to the same
   mesh.
  `files: crates/model/src/mesh.rs,crates/project/src/lib.rs,crates/engine/src/object_cmds.rs,app/src/file_picker.rs` — `34824ab`

- `[x]` **K8** a mesh is an asset the scene owns, and the document holds its hash
  Why: The owner's rule, 2026-11-28: an object imported from any format is stored as an asset,
   and the document holds the hash to it. K7 made the file name the hash, but the document
   still carries the mesh itself: Geometry::Mesh(Mesh) is inline in memory and the assets are
   derived when the scene is saved. H1 builds on this, and a scene that places one imported
   hinge in twenty doors would hold twenty copies of its mesh in memory and only dedupe them on
   disk.
  Shape: `model::AssetHash` is the SHA-256 of a mesh's own payload bytes in lowercase
   hexadecimal, and `Mesh::asset_bytes` is that payload: the model's magic, a version, the two
   counts, then positions as little-endian `i64` micrometres and faces as `u32` indices, read
   back with the mesh's own limits before any allocation. `MeshAsset` is the payload once,
   shared — a name and an `Arc<Mesh>` — and `Geometry::Mesh` holds one, so twenty nodes that
   carry one hinge hold one hinge and equality is the name. A `Project` value serializes the
   name beside the payload so a `serde` round trip is one value; the scene writer drops the
   payload, writes each named asset once as `assets/<digest>`, and the loader decodes each
   entry and lets the document verify that the name is the digest of what it received. An edit
   is copy on write (`Geometry::set_mesh`, `move_mesh_vertices`), so a shared mesh never
   changes under another node, and undo snapshots clone the `Arc`s rather than the payloads.
  Done: Tests: adding one mesh to two nodes yields one asset and two references; a vertex edit
   moves one node to a new hash and leaves the other's asset byte-for-byte the same, in one
   undo entry; a scene saves and reopens with its assets; a reference the container does not
   carry and asset bytes that do not hash to their name are readable refusals; the golden
   carries its mesh as an asset entry and no positions in scene.json; cargo xtask ci is green.
  `files: crates/model/src,crates/mesh/src/lib.rs,crates/project/src/lib.rs,crates/engine/src/mesh_cmds.rs,crates/ui/src/mesh_edit.rs,app/src` — `18c06fd`

- `[x]` **K7** a scene is one container file, and a mesh asset lives inside it
  Why: Hundreds of scenes in one folder: a loose asset beside a loose scene cannot say which
   scene owns it, and a person who copies one file loses the mesh. The owner's rule is one file
   for a scene, a folder for a package.
  Shape: `.z3l` becomes a container of our own — a header, an entry table, `scene.json` and
   `assets/<hash>` blobs — with no compression, no C and all three platforms; it is written
   atomically as today. `Geometry::Mesh` keeps its model shape and its file form names an
   asset; a mesh two nodes share is stored once; the catalogue package stays a folder of
   records, pictures and scene containers. Ties to scene-file.md §10's open question and ADR
   0096.
  Done: A scene that carries a mesh saves and reopens as one file, two nodes with one mesh
   store it once, and a truncated or foreign container is a readable refusal with the previous
   file intact.
  `files: crates/project/src/lib.rs,crates/model/src/mesh.rs,crates/project/tests/scene_file.rs,crates/project/tests/golden` — `bddd025`

- `[x]` **O13** a part document is authored once and instantiated everywhere
  Why: A door must pick up an edited hinge, and a copy frozen at insertion cannot.
  Shape: A part-document contract checked on load, an instance node resolved with the cycle,
   depth and budget guards, catalogue.detach, a placeholder from the recorded bounds, STL
   import into an empty document.
  Done: A changed hinge reaches two doors without a rebuild, a cycle is refused with its chain,
   and detach turns an instance into nodes in one undo entry.
  `files: crates/model/src/node.rs,crates/model/src/tree.rs,crates/project/src/lib.rs,crates/engine/src/scene_cmds.rs` — `dbe87bb`

- `[x]` **O12** a contour names its cutter, a groove does not
  Why: A contour milled with a 2 mm cutter has 2 mm corners, so the document must name the
   tool; a groove only needs its width.
  Shape: Milling stores a cutter ItemId, depth and offset; a groove stores width and depth;
   tools are items and the park is its own package; a missing cutter is a diagnostic with the
   last offsets.
  Done: A milling record round-trips with its cutter and a cutter outside the park is a
   diagnostic, never a narrowed cut.
  `files: crates/model/src/panel/machining.rs,crates/catalog/src/view.rs,crates/catalog/src/starter.rs,crates/engine/src/diagnostics.rs,crates/engine/src/session.rs,crates/param/src/machining.rs,crates/ui/src/machining,crates/mesh/src/lib.rs,crates/export/src/rows.rs,crates/text/src/messages.rs` — `0007e21`

- `[x]` **X143** Escape leaves the panel tool at once, and its menu offers Finish
  Why: The Panel cell's tool keeps the maker in the mode: its distance plates take the keyboard
   on hover, so the first Escape only returns a direction to the pointer and the mode stays
   armed — with a hand that moves, the Escape never lands at all. The fill's context menu
   offers the class, the build, the spread and the mounting but no way out of the tool.
  Shape: An Escape with the fill armed leaves it in one press and drops the preview numbers
   with it, while the move gesture keeps the release-first order of ADR 0103; one NodeAction
   row and one Message add «Закончить» to the fill's menu, and the shell resets the ghost and
   the plates.
  Done: One Escape with the Panel tool armed leaves it and writes nothing; the menu's Finish
   row does the same; a typed gap of a carried piece still returns to the pointer first; a
   RawInput test drives the key and the row; cargo xtask ci is green.
  `files: app/src/document.rs,crates/ui/src/node_actions.rs,crates/ui/src/editor/cards.rs,crates/text/src/messages.rs` — `6553f8b`

- `[x]` **O11** placement rules are typed tables
  Why: System 32 and a supplier's hinge table are data a workshop owns, not code we write.
  Shape: RuleTable with typed axes and cells, completeness and overlap checked on load,
   precedence item then prototype then standard, one command and one undo entry.
  Done: A 32-panel yields the expected positions, and an uncovered overlay or door thickness is
   refused with the axis named.
  `files: crates/catalog/src/catalogue.rs,crates/engine/src/panel_cmds/panel.rs,crates/ui/src/panel_card.rs` — `9e74869`

- `[x]` **O2** a workshop's own numbers live in a file the build reads, not in the code
  Why: Panel thickness, shelf pitch, the maximum span, drill distances and gaps belong to the
   workshop, and today they are literals in a scenario. Where the file lives is an open
   question, so the task waits for its answer.
  Shape: One versioned file read through the atomic writer in app/src/settings_store.rs,
   validated on load, offering defaults to the card; a value outside its range is a sentence,
   not a fallback.
  Done: A test loads a standards file, a command takes its default from it, and a stale file is
   a notice.
  `files: app/src/settings_store.rs,crates/model/src/` — `73588dd`

- `[x]` **K6** the build names itself: version, commit and file format in one line
  Why: Every development build calls itself `0.1.0`, and the first line of `z3l.log` says only
   "Z3L starts", so a bug report cannot name the build that produced it while the product is
   unreleased (the owner's question about versioning, 2026-11-27). The file carries
   `schema_version` 38, which names the format and not the binary, and `z3l --help` has no
   `--version` at all.
  Shape: A build stamp of three numbers and one sentence: the workspace version, the commit
   `git describe --always --dirty --abbrev=8` names at compile time, and
   `Project::CURRENT_SCHEMA_VERSION`. `app/build.rs` asks git and emits `Z3L_COMMIT`, empty
   when there is no repository or the answer is not printable, so a source tarball still
   builds. One module `app/src/build_info.rs` owns the sentence (`Z3L 0.1.0 (5574772-dirty,
   file format 38)`) through `ui::theme::PRODUCT_NAME`, so the name is not written twice (ADR
   0135). The log's first line prints it, and `z3l -V | --version | version` prints the same
   line and exits 0; USAGE gains the row.
  Done: Tests: `describe` prints the commit when there is one and the sentence without it when
   the field is empty; `line()` carries the workspace version and the current schema, so a bump
   cannot strand it; `parse` reads `-V`, `--version` and the word `version`; USAGE names
   `--version`. By hand: `z3l --version` prints the line, and the first line of `z3l.log` after
   a launch carries the same one. No version is bumped and no release is cut: the stamp names a
   build, not a release (ADR 0258), and the gate is green.
  `files: app/build.rs,app/src/build_info.rs,app/src/cli.rs,app/src/main.rs,README.md,CHANGELOG.md` — `bf28762`

- `[x]` **X142** the starter kinds and the new property rows are English in a Russian catalogue window
  Why: O22 shipped eight kinds and five property rows whose slugs the interface table does not
   know, so a workshop reading the window in Russian sees English words; X140 fixed the same
   gap for the two rows that shipped then, and the table is the one place the shipped
   vocabulary is translated.
  Shape: The eight kind slugs and the five property slugs join `kind_label` and
   `property_label` with a message pair each, and a slug no table knows keeps the label its
   package wrote, because a supplier's vocabulary is the supplier's own. The test names one
   slug per group.
  Done: The shipped kinds and property rows read in the window's language, a supplier's own
   word stays as written, and `cargo xtask ci` is green.
  `files: crates/ui/src/catalogue.rs,crates/text/src/messages.rs` — `2312be0`

- `[x]` **X141** a record carrying a row its kind takes from a set is refused when its package is read
  Why: ADR 0255 composes a kind's schema from the sets it cites and `Catalogue::new` folds them
   in, but `source::load` turns a record into an item against the kinds exactly as the file
   wrote them: every row a set provides read as an unaccepted one, so a package that cites sets
   (the starter package's own shape) could be written and never read back. Measured while
   filling a workshop's catalogue: kind `assembly` accepting nothing, item `1-401` carrying
   `article`, refused with "carries 10, which kind 8 does not accept".
  Shape: The fold happens in `load` as well as in `Catalogue::new`:
   `KindRegistry::new(..).expanded(&sets)` before the records are turned into items, because a
   record becomes an item before the catalogue exists. A regression test writes a folder whose
   kind cites a set and asserts the snapshot answers the record's row, so the read path is
   covered and not only the in-memory one.
  Done: A package whose kind cites a set loads with the record carrying a set-provided row, and
   cargo xtask ci is green.
  `files: crates/catalog/src/source.rs` — `1f94943`

- `[x]` **O22** the starter package carries the shop’s sections, its standard sets and its units
  Why: The starter package ships two kinds; a workshop’s first run needs the sections the owner
   listed — materials, profiles and cutters, banding, components, assemblies — and the standard
   sets and unit rows they are written in.
  Shape: `starter.rs` gains the folder tree, the standard sets (`sheet`, `sheet-material`,
   `linear`, `banding`, `price`, `purchase`), the units and the kinds (chipboard, MDF, HDF,
   glass, edge banding, profile, component, assembly) with their traits; every row is data a
   consumer already asks for through a view.
  Done: A default catalogue answers a board, a band and a profile through their views; the
   folder tree lists the sections; a kind’s accepted rows come from its sets.
  `files: crates/catalog/src/starter.rs,crates/catalog/src/view.rs` — `4ca38d1`

- `[x]` **O21** the registry carries sets, units and folders, and a record carries its folder and its unit
  Why: ADR 0255 composes a kind’s schema from property sets and files a record in a folder; the
   catalogue has neither, and a kind repeats every row it shares with its neighbours. The
   shop’s own numbers (density, texture, homogeneity) and its files (a picture) have no type
   either.
  Shape: `Set`, `Unit` and `Folder` registries beside `Kind`, `Property` and `Family`; a kind
   cites sets and `accepts`/`required` expand once at load; `Bool`, `Number { unit }`, `Asset`,
   an ordered `Enum` and the `Set` mode in `PropertyType` and `PropertyValue`; `folder` and
   `unit` on the envelope; the schema bumped and the old loader deleted (ADR 0096).
  Done: A kind citing two sets accepts their union and still refuses a missing required row; a
   folder cycle, an unknown unit and a repeated set value are refusals naming the row; a length
   typed at 18.5 mm round-trips as 18 500 µm; `cargo xtask ci` is green.
  `files: crates/catalog/src/kind.rs,crates/catalog/src/property.rs,crates/catalog/src/wire.rs,crates/catalog/src/item.rs,crates/catalog/src/catalogue.rs` — `9f9ec01`

- `[x]` **G5** a body's profile carries holes, so the frame between two rings is a part
  Why: G4 refuses a face with a hole because a body carries one ring: `Constructive { path,
   features }` cannot store a profile with holes, although the kernel Profile and a panel core
   already do. A maker who pulls the frame between two nested rings is told the area has a hole
   and cannot become a part.
  Shape: The profile becomes outer plus holes: the payload's wire form, its validation, the
   extrusion compiler, the mesh and the golden file change together, with schema 38 and no
   migration (ADR 0096). The area command stops refusing and hands the face's holes to the body
   it creates.
  Done: A test extrudes an annulus into one body whose profile carries the hole, the golden
   file round-trips it, and `object.area.extrude` on the frame of two nested rings creates it;
   `cargo xtask ci` is green.
  `files: crates/model/src/object.rs,crates/model/src/project/mod.rs,crates/param/src/constructive.rs,crates/param/src/profile.rs,crates/param/src/lib.rs,crates/mesh/src/lib.rs,crates/engine/src/area_cmds.rs,crates/ui/src/area.rs,crates/ui/src/editor/tests.rs,crates/text/src/messages.rs,crates/project/tests/scene_file.rs,crates/project/tests/make_golden.rs,crates/project/tests/golden/scene.z3l,app/src/frame_tests.rs,docs/domain/geometry.md,plan/map.md,plan/debt.md` — `81afba5`

- `[x]` **O20** the directory’s shape is decided: a kind composes sets, a record is filed, a unit is a row
  Why: The four levels cannot be four types: thickness and decor are values, so a kind per
   thickness is a table no consumer reads. The decision and the specification are written; the
   code that carries them is O21 to O25.
  Shape: ADR 0255 and 0256, and `docs/domain/nomenclature.md` §1, §3, §4.1, §4.2, §5.1–5.6,
   §11, §12, §14, §16–§18; the decisions README rows are the primary’s, added with the merge.
  Done: `cargo xtask docs` lists both records, the specification names every field and refusal
   they add, and the code that follows is O21 to O25.
  `files: docs/decisions/README.md,docs/domain/nomenclature.md` — `68d2533`

- `[x]` **X140** the catalogue screen cannot leave its registry, and its starter rows are English in a Russian window
  Why: Two defects of the catalogue screen, reported by the owner after O19 landed. First, the
   screen cannot leave its registry: the two view selectors live inside `tree()`, which
   `show()` calls only while the items view is up, so choosing *Registry* draws a body that has
   no way back — the window is trapped until it is closed. Second, the words are not the
   interface language: `Sheet material`, `Edge banding`, `Thickness` and `Decor` are the
   starter package rows the crate ships, drawn verbatim by `kind.label()` and
   `property.label()`, and the registry rows add English type names (`length 1…1000 mm`, `text
   to 48`) from `type_name`. The screen therefore speaks Russian around two columns of English,
   while a workshop that chose Russian reads the starter rows every day.
  Shape: The selectors move out of the tree and into `show()`, above the left column, so the
   two views share one switch and neither can hide the other; `tree()` and `registry()` keep
   only their body. The starter rows get words in `crates/text`: the two kinds and the eight
   properties are ours, so a table keyed by slug answers the interface language and any other
   slug keeps the label its package wrote, because a supplier*'s vocabulary is the supplier*s
   words and not ours. `type_name` takes the language and returns a `Message` with its range
   (`length {}…{} mm`), so no English phrase is built in `ui` any more. The package*s own name
   stays data.
  Done: Tests: a headless frame clicks *Registry* and then *Items* and asserts the view came
   back, and the two selectors are painted in both views; the starter kind and property labels
   read «Листовой материал», «Кромка», «Толщина», «Декор» in Russian and the English pair in
   English; a slug no table knows returns the label its package carried; a registry row names
   its type in the interface language. `cargo xtask ci` is green.
  `files: crates/ui/src/catalogue.rs,crates/text/src/messages.rs` — `c34a25d`

- `[x]` **O19** the catalogue is called the catalogue, and its window speaks the workshop's language
  Why: The record set is named `directory` in the application, on the command line and in the
   message table, while the concept is the catalogue: the crate is `catalog`, and the prose of
   `docs/domain/nomenclature.md` §1, `plan/map.md` and every decision call it the catalogue.
   The English word names a folder before it names a list of goods, and this tree already
   spends it that way in 254 places (`Settings::directory_root`, `DIRECTORY_DIR`,
   `directory_watch`, `config_dir`), so `DirectoryEditor` reads as a folder editor. The owner
   ruled 2026-11-27: the surface is **Справочник номенклатуры** and the code word is
   `catalogue`. The second window also never reads the language the workshop chose —
   `ui::set_language` is called by the shell alone — so its body falls back to English and its
   OS title is a `Lang::En` literal, which is why a workshop that picked Russian reads an
   English window.
  Shape: Two commits, one per kind of rename. The surface: the verb `catalogue` in
   `app/src/cli.rs` (`z3l directory` leaves the usage, and before 1.0 no alias survives it, ADR
   0096), `ui::CatalogueEditor` in `crates/ui/src/catalogue.rs`, `app/src/catalogue_app.rs` and
   `catalogue_watch.rs`, the message keys `Directory*` to `Catalogue*` with «Справочник
   номенклатуры» as the Russian title, the two rows of `plan/map.md` and the term in
   `docs/domain/nomenclature.md` §1; ADR 0158 keeps its file name and gains a line saying which
   word the surface uses now, because a decision is history. The domain type:
   `catalog::Directory` to `Catalogue`, `DirectorySource` to `CatalogueSource`,
   `default_directory` to `default_catalogue` and the two hundred mentions across thirty-six
   files, compiler-driven, no behaviour; the filesystem sense of the word (`directory_root`,
   `DIRECTORY_DIR`, `config_dir`, the `folder` argument) keeps it, because there the word is
   right. The language: the window reads the settings file the shell already reads, through
   `settings_store`, and calls `ui::set_language` before its first frame, so body and title
   follow `Language::Russian`; the OS title stops being a literal.
  Done: Tests: `z3l catalogue` parses to the window and `z3l directory` is a usage refusal; no
   identifier naming the catalogue says `Directory` (the filesystem sense stays), and the crate
   `catalog` keeps its name and its `use` lines; a headless test drives the window with
   `Lang::Ru` and asserts the Russian toolbar label and the Russian title, and with `Lang::En`
   the English pair; a test loads a settings file carrying `russian` and asserts the window
   draws Russian on its first frame, from the store and not a literal; `cargo xtask ci` is
   green.
  `files: app/src,crates/ui/src,crates/text/src,crates/catalog/src,plan/map.md,docs/domain/nomenclature.md` — `9d518d6`

- `[x]` **O16** a catalogue record refers to a library material instead of describing it
  Why: docs/domain/nomenclature.md section 7 promises an Appearance block on the record:
   colour, a texture reference, roughness, metallic. The owner's model is the other way round:
   materials live in their own library (Y8) and a nomenclature record refers to one. Two
   descriptions of one material disagree on the first order, because the panel would name the
   record oak while the render read an inline block and drew another wood.
  Shape: An optional material reference on the nomenclature item envelope, the stable id the
   library hands out; the wire schema and its golden file in the same change (ADR 0096: before
   the first release the format has no past); a view::material reader beside board and banding;
   and section 7 rewritten, with the Appearance block retiring and a reference replacing it. A
   record whose material is gone is a diagnostic over a record that still resolves, the way an
   absent catalogue item already is. A panel, a band and a hardware item refer the same way:
   what differs between them is their kind, not how they speak about a material.
  Done: Tests: a record with a material answers its id and one without answers none; a record
   naming a material that is not there is a diagnostic and still resolves; the golden file
   matches the current schema; a zero id is refused; cargo xtask ci is green.
  `files: crates/catalog/src,docs/domain/nomenclature.md,crates/catalog/src/wire.rs` — `ff06175`

- `[x]` **X139** the material window stops the frame on a record with a coat, and the gloss unit never reaches the row
  Why: Observation (the owner): pressing *Materials* in the render place ended the program with
   `add_space makes no sense in a grid layout` (egui 0.37 `ui.rs:1801`). Expectation: the
   window draws any record the library holds, a coat included. Suspected cause, reproduced
   headless in the same session: the coat grid in `crates/ui/src/material_window.rs` draws each
   channel's `Scrub` straight into a grid cell, and a field with a unit asks its layout for the
   air before that unit (`crates/ui/src/scrub.rs`); a grid has no air, and `egui` stops the
   frame. Which record is drawn decides whether it fires: a library whose first record carries
   a coat crashes on the frame the window opens.
  Shape: The field and its unit are one `ui.horizontal` inside the grid cell — the pattern the
   base grid's colour row and the product card's corner rows already use — taken by both of the
   window's grids, so a channel that gains a unit later cannot bring the defect back. `Scrub`
   keeps its own rule rather than learning the grid's: a field with a unit is placed in a
   layout that can take air, and the caller that cannot says why.
  Done: A headless frame test over the open window draws a record with a coat: the gloss number
   and its `%` are in the frame's drawn text and the frame does not stop; `material_window`'s
   other tests stay green; cargo xtask ci is green.
  `files: crates/ui/src/material_window.rs,crates/ui/src/scrub.rs` — `d6d8d95`

- `[x]` **X138** the render place shows the work area's drawing pointer over its own margins
  Why: Observation (the owner): with the Render place open, the pointer over the place's
   margins — the rail of numbers, the status row, the air beside the picture — is the work
   area's square and crosshair, not the system arrow. Nothing in the place is drawn, dragged or
   picked: it is a view of an image. Suspected cause, from the code and not yet reproduced in a
   frame test: `App::draw_work_cursor` (`app/src/main.rs`) asks the active tab for its
   `scene_rect()` and hands it to `work_cursor::show`, which hides the system cursor and paints
   the square inside that rectangle (`app/src/work_cursor.rs`); with the place open the
   document's scene rectangle still names the workspace's area, so the work cursor keeps the
   place it no longer has.
  Shape: The place is not a work surface, so the work cursor has no scene while it is open: the
   shell hands `work_cursor::show` no rectangle (the same answer the shell already gives where
   the work area is absent) and the system arrow stays everywhere in the place, the picture
   included. The viewport keeps its own cursor untouched: this is one condition at the call
   site, not a second pointer rule.
  Done: A headless frame test: with the place open, the pointer over the rail and over the air
   beside the picture reads `CursorIcon::Default`; the same pointer back in the viewport reads
   the shell's square again; cargo xtask ci is green.
  `files: app/src/main.rs,app/src/work_cursor.rs,app/src/frame_tests.rs` — `2f3d60a`

- `[x]` **X137** the evenly fill's two end fields lose the keyboard: Enter locks one and Tab can no longer reach either, and Escape suspends the plates for the rest of the gesture
  Why: Observation (the owner, while the Panel cell laid a row of shelves with «Равномерно»
   chosen on the tool card): a number typed into one of the row's two end fields cannot be
   followed by a Tab into the other end and a number there; Enter on an end fixes that end and
   afterwards the number cannot be overwritten and Tab does not reach the other end; Escape
   clears the lock, but Tab never gives the cursor back to a field. Reproduced headless over
   `evenly_harness` (a shelf fill with `FillSpread::Even`, the pointer on the near plate): the
   near air takes 80 mm and the far plate takes 120 mm after a Tab, so the plain path works;
   Enter on the far plate then locks it and the row's two airs jump from 80/120 to 600/120
   although a lock must not move the boards; the plate still owns the keyboard, and the Tab
   after it leaves the low side active with no field owning the keyboard, so a number typed
   then lands nowhere (twenty idle frames and the values do not move). Escape clears both locks
   and re-spreads the row (351/351), and from there neither Tab nor a typed number changes
   anything: the row keeps three plates on screen that cannot be typed into, and the plate
   takes no pointer, so the maker has to leave the work area and come back. Expectation: Enter
   locks the face where it stands and draws the glyph without moving the row; Tab always walks
   to the other end and that field takes the numbers typed into it, locked or not; Escape gives
   the part back to the pointer but the next Tab or pointer move hands the keyboard to the end
   the pointer names, so the gesture never leaves a plate nobody can type into. Suspected
   cause: the keyboard is `DistanceFields`' own state — `begin` consumes Tab and asks `Scrub`
   for the focus, `end` writes `focused_id` from `ui.memory().focused()` and re-activates
   whichever row reported `focused`, so a request made while the locked plate still holds
   egui's focus is dropped and `focused_id` keeps the other plate's id; and Escape sets
   `suspended`, which only `reset`/`dismiss` clear, so `begin` stops auto-activating a side and
   `tab()` has no active side to walk from (crates/ui/src/distance.rs, 656-750). The lock
   moving the row is `plan_row` fed by `pinned_start`/`pinned_gap` in `update_row`.
  Done: Tests over `evenly_harness` in `app/src/frame_tests.rs`: a number typed into the near
   plate, a Tab and a number typed into the far plate leave both airs at what was typed; Enter
   on an end leaves the row's two airs where they stood, and a Tab after it still hands the
   keyboard to the other end, where a typed number lands; Escape gives the part back, and a Tab
   after it (and a second one) returns the keyboard to a plate and a typed number lands; the
   whole sequence runs without the pointer leaving the work area; cargo xtask ci is green.
  `files: crates/ui/src/distance.rs,app/src/document.rs,app/src/frame_tests.rs` — `18b0dae`

- `[x]` **U129** U129 a person gives a node one of the workshop's materials, and the card lists the library
  Why: Y7 made every surface of a panel or an object wear one record of the render's library,
   and it reads that record from the document — but nothing writes the slot in the window. A
   shop can only name a material in the scene file by hand, so the frame's ability is invisible
   until the card and a command exist (ADR 0245).
  Shape: Two ways in, one command: a `node.material.set` with its stable id, a README-style
   inventory row, an icon, the card and the palette place, and one undo entry; a picker that
   lists the session's library by name, says so when the library is empty and clears a slot;
   the record a node names is resolved by the session, so a missing one is a readable
   diagnostic naming the node and the id rather than a silent placeholder. The catalogue's own
   link is O16's, not this entry's.
  Done: Tests: a command assigns and clears a slot in one undo entry each; the picker lists the
   library's names and refuses nothing when the library is empty; a node whose record is gone
   is a finding the inspector prints; cargo xtask ci is green.
  `files: crates/engine/src/node_cmds.rs,crates/engine/src/session.rs,crates/ui/src/material_slot.rs,crates/ui/src/panel_card.rs,crates/ui/src/object_card.rs,crates/ui/src/inventory.rs,crates/ui/src/palette.rs,crates/text/src/messages.rs,assets/icons/actions/material.svg` — `ff99183`

- `[x]` **N31** a panel's end carries a trim, so a board can be shorter or longer than its nominal size
  Why: The owner: a standard panel will carry edge trims — a positive value shrinks the size at
   that end, a negative grows it. The overlay wall is the same mechanism read the other way:
   its lap is a negative trim, so without one field the board would grow a second way of being
   bigger than its nominal size, and the cutting list would print two stories of the same
   number. Nothing today can make a board 2 mm shorter at one end than its nominal size: the
   rectangle panel has a size, a bow and four corner radii, and every edge is exactly where the
   size says.
  Shape: Four trims on a standard panel, one per end in the panel's own frame, a Length each,
   zero by default and stored on the part. The rectangle outline generator applies them —
   positive inset the end, negative push it out — so the outline, the derived mesh, the bounds
   and the order package all read one number, and two equal trims on opposite ends leave a
   rectangle while unequal ones leave a trapezoid the shape classifier already knows.
   panel.trim.set writes one or more ends in one undo entry and refuses a trim that would leave
   the board empty; panel.resize keeps the trims as they are, because a resize writes the
   nominal size and the trim is what the shop does to it. The card gains four scrubbing fields
   with the unit outside the box and a line that says the manufactured size beside the nominal
   one. The overlay wall of its own task stores its lap as a trim of the opposite sign instead
   of a fifth field, and docs/domain/classes.md and the ADR say the trim is document data with
   a sign convention. The schema bumps and the old loader is deleted in the same change (AGENTS
   4.5).
  Done: A board with one 2 mm trim and one -14 mm trim answers the manufactured outline the two
   numbers name, and the mesh, the bounds and the exported sizes agree; panel.trim.set is one
   undo entry and refuses a trim that empties the part; a resize keeps the trims; two equal
   opposite trims classify as a rectangle; the card edits all four and shows the manufactured
   size; the overlay wall reads its lap through the same field; the schema version moved and no
   migration code exists; cargo xtask ci is green.
  `files: crates/model/src/panel/geometry.rs,crates/model/src/panel/mod.rs,crates/engine/src/panel_cmds/panel.rs,crates/ui/src/panel_card.rs,crates/export/` — `aa41181`

- `[x]` **Y16** the viewport shows the decor's tiling as a grid, so the scale and the seam are seen before a render
  Why: The mapping is invisible until a final render is drawn: a person cannot tell whether a
   veneer's picture covers 600 mm or 1200 mm, where the seam falls on a door, or whether the
   grain runs along the board. A 3D editor the person knows shows a UV or checker grid for
   exactly this, and the viewport already samples the same `scene::Decor` the tracer does, so
   the grid is a view mode and not a document change.
  Shape: A view toggle beside the existing display switches (`view.decor_grid`), off by default
   and remembered per tab like the other view flags: while it is on, every decorated drawable
   draws the decor's tiling as a checker — or the decor with a grid over it — so the scale, the
   turn and the seam are read at a glance, and a surface with no decor keeps its plain tone.
   The line weight and the step come from the theme and from the decor's own `covers`, never
   from a literal in a shader. The one `scene::Decor::uv` runs for the overlay, the viewport's
   shading and the tracer, so the grid cannot disagree with the print.
  Done: Tests: the toggle is view state and moves no revision; a fixture drawable shows one
   tiling per `covers` millimetres with the seam where the coordinate wraps; the overlay is off
   by default and survives a document switch; cargo xtask ci is green.
  `files: crates/ui/src,crates/scene/src/decor.rs,app/src/scene_build.rs,crates/render/src` — `91e6a47`

- `[x]` **Y15** each object carries its own decor mapping — a scale, an offset and a turn — instead of inheriting the record's
  Why: `scene::Decor::uv` projects a drawable's local XY by the record's `covers` and `turns`,
   so every board of a cabinet wears a veneer at one scale and one turn: the grain of a door
   cannot be run along its height while the shelf beside it runs along its width, and a small
   part cannot be shown at a finer scale than a large one. The mapping is one plain planar
   projection from the local frame; there is no per-node scale, offset or quarter turn and no
   choice of the axis it projects along. `AGENTS.md` §4.9: the document field is designed with
   the owner before it is written.
  Shape: A per-node mapping stored beside the node's render material — a scale (a length per
   picture width), an offset in two axes and a quarter turn — with the record's own numbers as
   the quiet answer, so a node that says nothing draws exactly as it does today; one command
   (`node.decor.set`) and one undo entry; the frame composes the mapping with the record's
   decor, so one picture still textures the whole cabinet and the viewport and the tracer keep
   reading one `scene::Decor`. The card that draws it sits beside the render material slot U129
   adds. **Open for the owner before the field is written**: does a person choose the
   projection axis per face (top, front, side), or does a panel keep its local plane with only
   scale, offset and turn? A real unwrap is not this task: a contour part is a prism, and a
   shop aligns a grain rather than unwrapping a body.
  Done: Tests: a node's mapping is document data — serialized, one undo entry per command, and
   a node without one draws the record's own numbers; a scale, an offset and a quarter turn
   each move the coordinate the viewport and the tracer compute, through the one shared
   function; a hostile mapping (a zero scale) is refused; cargo xtask ci is green.
  `files: crates/model/src/project/node_cmds.rs,crates/scene/src/decor.rs,app/src/scene_build.rs,crates/ui/src/panel_card.rs` — `1e67073`

- `[x]` **Y14** a material is created and edited in the window, and the file it writes is the one the render reads
  Why: Every board in a cabinet is drawn from a record of the render's library, and today that
   record exists only in `library.json`: ADR 0244 states that nothing edits a material yet — a
   shop writes the file by hand and drops its scans into `textures/` — and it filed the card
   that authors a record as its own task. The record is the whole vocabulary the tracer has:
   base colour, decor picture with its size and turn, roughness, metallic, ior, transmission,
   absorption, and one coat of weight, gloss and ior. A shop that cannot author it cannot buy a
   decor it does not already have, and a wrong number is found only by rendering a plate.
  Shape: A Materials page in Settings, where the workshop's own file already lives, drawn from
   the session's `Library`: the records listed by name and id with their picture, a record
   editor for the base's fields and one coat, and a preview swatch so a decor's scale and turn
   are seen before a scene opens. A picture is chosen through the existing `file_picker` order
   and named by a path relative to the store's folder, as `materials::Decor` already demands. A
   new record takes a fresh `MaterialId`; saving writes `library.json` through
   `materials::Store` atomically — the same file the watcher reads — so the page swaps the
   library into every open tab the way Y8 already does and no revision moves. Deleting a record
   a node names is refused with the nodes named, or allowed with the diagnostic the frame
   already prints; that choice is the owner's. `ui` never sees `wgpu`, so the preview is a flat
   swatch of the colour and the picture, not a traced board.
  Done: Tests: a record created in the page is in `library.json` and in the next frame; a
   hostile record (negative roughness, an ior below one, a `covers` of zero) is refused with
   the field named and the file untouched; an edited record changes the frame and not the
   document's revision; a chosen picture lands under `textures/` and the record names it
   relatively; a record a node names is not deleted silently; cargo xtask ci is green.
  `files: crates/ui/src/settings.rs,crates/materials/src/store.rs,app/src/materials_watch.rs,app/src/file_picker.rs` — `5f8d30c`

- `[x]` **Y12** a render needs no chosen file, and the plate is saved when the person says so
  Why: The Render place refuses to start until a destination is chosen: `RenderPlace::start`
   answers "choose a file to write the image to" while `settings.path` is `None`
   (`app/src/render_place.rs`), and the page's only way to set it is the destination row beside
   the button (`crates/ui/src/render_page.rs`, `destination`). A person who wants to see the
   picture at print size must first decide where it goes, ends up with a file nobody asked for,
   and cannot stop and start a plate without watching a path they will replace. The run is the
   picture; the file is a separate act.
  Shape: (1) The run takes no destination: `final::Settings` keeps the exposure and the studio,
   and `final::run` hands the finished `Image` back instead of writing it — `encode_png` and
   `write_atomic` stay in `final` and become the save's own path, so the crate still owns the
   one file it writes and no second encoder appears. (2) The place keeps the full-resolution
   image after the run (f32 RGB, 12 bytes a pixel; A4 at 300 dpi is about 100 MB and the cap is
   `MAX_PIXELS`), so saving needs no second run, and the exposure re-tones that image and not
   only the display-sized snapshot. (3) The page: the destination row becomes a Save row —
   disabled until a run has an image, one button that asks the system file manager through the
   existing `file_picker` order and writes the kept image at the exposure the page shows;
   `Render` is enabled with no path at all. (4) A save that fails is a sentence on the place
   and keeps the image; a second save writes another file. (5) A cancel writes nothing (already
   true) and now leaves nothing to clean up. (6) ADR 0250 and ADR 0211 state the destination as
   the render's setting; the record is amended: a run's output is a picture, and where it lands
   belongs to the save. The command line keeps `--out`: a headless render has nobody to ask.
  Done: Tests: a run with no destination writes no file and hands an image back; the place
   starts with no path and holds the image after the run; a save writes the PNG the exposure
   names, and a second save writes another; a failed save leaves the image and says why; the
   page's Render button is enabled with no destination and its Save button is not, until an
   image exists; cargo xtask ci is green.
  `files: app/src/render_place.rs,crates/ui/src/render_page.rs,crates/final/src/job.rs,app/src/main.rs` — `b1bab21`

- `[x]` **Y10** a pane can be frosted, so a glass front scatters what it transmits
  Why: `final::bsdf::sample` refracts through a pane with `refract(wo, ratio)` — a smooth beam
   — so every pane is clear float glass. A sandblasted or etched front is a standard furniture
   door and is not a different colour but a different surface: the transmitted light is
   scattered by the roughness the reflection lobe already has. Today the only way to draw one
   is a heavier Beer-Lambert tint, which darkens the pane instead of softening what stands
   behind it, and the tint is a property of the glass and not of its finish.
  Shape: Take the transmitted beam about the same microfacet normal the reflection lobe draws
   (Walter et al. 2007, §4), weighted by the GGX distribution the roughness names, with the
   refraction direction computed from that normal and the weight corrected by the Jacobian of
   the refraction — the η² and the cosine ratio the smooth path already carries as `ratio²` —
   and the exit interface sampled again. A roughness of zero stays exactly today's `refract`,
   so a clear pane is not changed by this entry. Total internal reflection and the Fresnel
   split stay where they are. A pane keeps its own `roughness` and is never a coat (ADR 0243):
   it scatters what it transmits, where a coat reflects, so the two are different lobes and
   neither stands in for the other. Caustics through a rough pane are found by chance and not
   sampled: the noise the entry adds is written into `plan/notes/`, and the transmitted
   radiance is checked against an analytic single-scattering estimate instead of a converged
   reference.
  Done: `final` tests: a rough pane's transmitted directions lie inside the lobe its roughness
   names, and a zero roughness reproduces the smooth refraction of today; a pane's total
   transmittance — reflected plus transmitted — stays within tolerance at roughness
   0.1/0.5/1.0; a device test renders the same bar behind a pane at roughness 0 and 0.6 and
   asserts the transmitted radiance spreads (its variance across the image rises) while the
   clear pane is unchanged; the added variance and the sample count it needs are written into
   `plan/notes/`; cargo xtask ci is green.
  `files: crates/final/src/bsdf.rs,crates/final/src/gpu/shader.wgsl,crates/final/src/device_tests.rs,crates/scene/src/lib.rs` — `9ead440`

- `[x]` **Y13** the filter stops at a board's grain, and a render can be written without it
  Why: Owner's report (2026-11-26): a render of a decor was mush. Measured on the H1346 board
   at 128 samples: local contrast 5.69 unfiltered against 0.96 filtered, so 83 % of the
   surface's own texture was gone. Two causes in one place: the filter's albedo stop was
   `SIGMA_ALBEDO = 0.05`, a value chosen for two paints a workshop names apart while a
   woodgrain's neighbouring texels differ by a few percent, and the guide the stop reads was
   written from the jittered first sample, so it carried the sampler's noise and could not be
   tightened. There was also no way to see what the filter costs: `z3l render` always wrote the
   filtered picture.
  Shape: The stop becomes a grain's step, `0.012`; that is only safe because the guide is exact
   — `write_guide` traces one ray from the pixel's centre on the first sample and answers the
   three things the filter reads (a light's face, a body, the studio), so an albedo step is the
   surface's own. `Settings::without_denoise` and `z3l render --no-denoise` write the samples'
   own average, which is both the knob a print bought with samples needs and the measurement
   the filter's clause needed. The viewport and the page keep the filter: this is the file's
   picture.
  Done: A unit test in `denoise` fails on the old constant (the wave collapses to 12 % of its
   amplitude) and passes on the new one; a device test asserts a filtered board is made of
   exactly the two texels it wears; `--no-denoise` is parsed and reaches `Settings`; the
   existing Y4 clauses — denoised beats raw against a reference, and 4096 samples move under a
   code value — still pass; cargo xtask ci is green.
  `files: crates/final/src/denoise.rs,crates/final/src/gpu/shader.wgsl,crates/final/src/job.rs,app/src/cli.rs` — `c5f1674`

- `[x]` **Y9** a varnished board shows a dielectric sheen over its decal instead of a flat matte
  Why: `final::bsdf::probabilities` gives `diffuse = 1 - metallic` and `specular = metal * (1 -
   multiple)`, so at `metallic = 0` an opaque surface has no specular lobe at all. The three
   lobes of Y1 and Y2 cover a diffuse board, a metal handle and a pane; the fourth surface a
   furniture catalogue sells — a lacquer, a melamine face, a gloss acrylic front, which is a
   dielectric specular layer over a decal — reads as matte clay, and no denoiser (Y4) turns
   that into the picture the owner points at. The number is already in the frame:
   `Surface::ior` travels to the tracer and is read for an opaque surface nowhere.
  Shape: A coat on `scene::Surface` and on the tracer's `Face.finish`, exactly as ADR 0243
   decides: a weight in 0..=1, a gloss in percent and its own ior. The lobe is GGX with the
   visible-normal sampling and the masking the conductor already uses, at the alpha the gloss
   maps to — `alpha = (1 - gloss / 100)²`, computed once where the record becomes a frame, so a
   gloss of 99 % does not turn into fireflies — drawn by the discrete pick the other lobes
   share, weighted `weight · F_coat · f · cos / pdf`, while the base's radiance is multiplied
   by the coat's transmittance `1 - weight · F_coat`. The four probabilities (diffuse,
   conductor, coat, transmitted) sum to one; a weight of zero draws nothing and is exactly
   today's picture; the three spare channels of `GpuFace` carry the coat, so a face keeps its
   144 bytes (`docs/performance.md` §2). A pane keeps the `is_pane` path untouched, and the
   viewport keeps its own shading: this entry changes the frame's value and the tracer, not
   `render`.
  Done: `final` tests: the coat's albedo by sampling equals the Fresnel-weighted specular
   integral by quadrature within tolerance at cos 0.1/0.5/1.0 and gloss 99/70/20; the four
   probabilities sum to one under every weight and every view angle; the summed opaque model
   answers at most its albedo and at least 0.9 of it at a 50 % gloss; a weight of zero is
   bit-identical to the picture without the entry; the conductor and `is_pane` tests are
   unchanged; a device test renders a matte and a 90 % lacquered sphere side by side and
   asserts the lacquered one is brighter in a grazing band while the two agree on axis; ADR
   0243 is cited by the code; cargo xtask ci is green.
  `files: crates/final/src/bsdf.rs,crates/final/src/gpu/shader.wgsl,crates/final/src/soup.rs,crates/final/src/device_tests.rs,crates/scene/src/lib.rs` — `e51bb13`

- `[x]` **Y6** the Render place shows the image as it is traced, and keeps the last one
  Why: Owner's ask (2026-11-21): the render window must show the picture, it must hand it over
  step by step where that is possible, and the render grows step by step toward a product a
  workshop can use. V-Ray and Blender are references a session looks at, never specifications
  it copies (AGENTS §1.3, §4.6): this entry is one step of that road, not a parity programme.
  Today the place reports a percentage and a path — `Stage::Done { path, width, height,
  samples }` in `crates/ui/src/render_page.rs` — the PNG is written once at the end and a
  person leaves the application to see it. ADR 0211 deferred exactly this: "a preview of the
  last image ... needs a texture the shell registers, which is why it did not come with this
  record", and `plan/debt.md` `[ui]` records the same gap: no preview, no status line of its
  own. A plate that takes minutes shows no sign of life, cannot reveal a wrong exposure or a
  wrong camera before it finishes, and leaves nothing to look at when it does.
  Shape: The quality bar is decomposed into our own words, never copied: the image is the
  surface, the numbers are a rail, the row under the picture says how far the render is, and
  the picture is still there when the run ends. (1) The page becomes image-first: the picture
  fills the room the shell gives the place, fitted to the image's aspect ratio and letterboxed
  against the panel ink, with the numbers column kept as a rail beside it; the split and its
  metric are chosen against `.pi/skills/ui-design/references/checklist.md` and recorded in an
  ADR, and ADR 0211's decision that the render is a place and not a modal stands. (2) The
  tracer moves from strip-major to sample-major — one sample over every strip, then the next,
  with the device accumulators held for the whole run — so the first checkpoint shows the
  whole frame at a low sample count and every later one refines it, where today a strip is
  finished before the next one starts and only the end of the run has pixels. (3) A checkpoint
  hands back a display-sized picture and not the accumulator: a small compute pass averages
  the accumulation into a buffer capped at 1024 on its longer side, because a full 8192-side
  accumulator would move 256 MB across the bus per checkpoint; the shell tone-maps it with the
  curve the file already uses, `Image::from_accumulation` then `to_rgba8`, so dragging the
  exposure re-tones the last snapshot instead of waiting for another run. (4) A bounded
  mailbox and not a queue: the worker publishes at most one snapshot the shell has not taken,
  on a checkpoint interval chosen so a 2480 × 3508 plate publishes about four times a second,
  and a snapshot nobody read is replaced rather than kept. `ui` still sees no `wgpu`: `final`
  hands a `Snapshot { width, height, samples, pixels: Vec<u8> }`, the shell registers and
  updates an `egui` texture (`register_native_texture`, as `app/src/document.rs` already does
  for the viewport) and the page draws it by `TextureId`. (5) The place owns its status row —
  resolution, samples done and total, elapsed and estimated time, destination — which closes
  the second half of the `plan/debt.md` `[ui]` entry. (6) The last snapshot survives the end
  of a run, a cancel and a trip to another document; a change of exposure re-tones it, while a
  change of size or samples needs a new run and the page says so. (7) A camera move or an edit
  made while the plate is drawn changes nothing: the frame was cloned at the press (ADR 0211).
  Done: Tests: a device test traces 128 × 128 at 16 samples and asserts at least three
   snapshots arrive with strictly increasing sample counts, each at the requested size, and
   that the last one is the finished image's pixels to the code value; a second test asserts
   the mailbox holds at most one unread snapshot, so a slow reader loses pictures rather than
   growing memory (a counter, not a wall clock); a cancel keeps the last snapshot on the page
   and writes no file; a page test drives the place with `RawInput` at two window sizes and
   asserts the picture is letterboxed inside the room, fitted and centred, and that the paint
   names the texture the shell gave it; an exposure change re-tones the last snapshot with no
   second run (a shell test on the tone map); the status row prints resolution, samples,
   elapsed time and destination out of `Stage`; the ADR is filed and listed; `cargo xtask ci`
   is green.
  `files: crates/final/src/gpu/mod.rs,crates/final/src/gpu/shader.wgsl,crates/final/src/job.rs,crates/final/src/image.rs,crates/final/src/device_tests.rs,app/src/render_place.rs,crates/ui/src/render_page.rs,crates/text/src/messages.rs,crates/ui/src/theme.rs` — `3bed423`

- `[x]` **Y11** a camera's lens is saved with the camera, and a render reads it from there
  Why: Owner's decision (2026-11-26): a camera's lens is the camera's own setting and must be
   saved in the document, not chosen again per render. Y5 put the aperture and the focus on the
   render's Settings (ADR 0248) because the studio had gone there; the owner names the other
   home, and it is the right one: a photographic camera is its lens, a saved scene must render
   the same picture from every door — the window, the command line and the assistant — and a
   number a maker spends time on must survive the session.
  Shape: CameraNode carries a CameraLens: an aperture radius and a focus distance in the
   document's own units, validated (0 to 500 mm of radius, a focus of at least a millimetre,
   and a pinhole needs no focus) with a pinhole default so a camera without one is the camera
   this tree always had. The camera card gains the two fields, one new command camera.lens.set
   writes them as one undo entry, and the schema moves to 35 with the golden regenerated (ADR
   0096). authored_camera maps the lens into the frame's Camera, so the tracer reads it from
   the camera it was handed, and the Render place renders through scene_camera so the
   document's camera is what its button uses. Settings::with_lens, its two fields, the page's
   two fields and --aperture/--focus go: one number, one home. ADR 0249 records the move and
   0248 is marked superseded.
  Done: Tests: a lens outside its range is refused on build and load and the document keeps the
   one it had; the camera round-trips the new field and an older schema is a readable error;
   the command writes one revision and one undo entry; the card reads the document and builds
   one request; authored_camera carries the radius and the focus into the frame; a render of
   the fixture through a document camera with an aperture is blurred and one with a zero
   aperture is the pinhole the Y5 test measured; cargo xtask ci is green.
  `files: crates/model/src/camera.rs,crates/model/src/project/camera_light_cmds.rs,crates/engine/src/scene_cmds.rs,crates/ui/src/camera_card.rs,app/src/scene_build.rs,app/src/main.rs,crates/final/src/job.rs,crates/ui/src/render_page.rs,app/src/cli.rs` — `fe5b1ae`

- `[x]` **Y5** the final camera has a lens: an aperture, a focus distance and a sample on the disc
  Why: The image the owner points at reads the way it does because of depth of field: a narrow
   focus band across the miniature furniture and everything else melted. Behind that sit the
   three things the plan already carries — bounce light, contact shadows and a denoised
   estimate — so the one capability the picture has and Y1–Y4 do not is the lens. A pinhole
   camera renders a product sharp, which is what a catalogue image usually wants; an aperture
   is what turns the same scene into an atmosphere shot, and it costs one more sampler
   dimension pair rather than a second renderer.
  Shape: The camera gains an aperture radius and a focus distance, with a target point the
   viewport can show, and the sampler spends one more dimension pair on a concentric disc
   around the lens origin; a zero aperture is exactly today's pinhole and costs nothing. The
   denoiser's guide already carries camera distance (Y4), which is what keeps the blur from
   smearing across the focus band. The viewport does not change: a lens is a setting of the
   render command, never view state.
  Done: Tests: a zero aperture renders identically to the pinhole (a golden comparison); a wide
   aperture at a 2 m focus blurs a point at 1 m by the thin-lens circle of confusion within 2%;
   a shallow-focus render of the fixture reaches the reference noise level at a sample count
   written into the note; the sampler's dimension-budget test still passes; `cargo xtask ci` is
   green.
  `files: crates/scene/src/camera.rs,crates/render/src/scene.wgsl` — `1251e81`

- `[x]` **L2** a window is a soft source: the document carries a rectangular emitter, and the tracer samples it
  Why: The image the owner points at is lit by one big source the size of a window: shadows
   that harden where the unit meets the floor, a niche interior lit by bounce, and a pane that
   clips to white. The document carries `Sun` and `Point` only
   (`crates/model/src/light.rs:23`), and a point light cannot make a shadow soft at one
   distance and hard at another, nor a visible bright pane. Without a rectangular emitter the
   final render (Y1–Y4) has nothing to sample by solid angle, and every interior it renders
   stays flat.
  Shape: A third light kind: a rectangle with a size in the document's own units beside the
   placement, colour and watts the other kinds carry, created and edited by one command and
   drawn in the viewport as a translucent pane with an outline so it is selectable and still
   out of the way. The viewport shades it as a source; the final render samples it by solid
   angle with next-event estimation and multiple importance sampling (Y2), and a pane the
   camera sees contributes its own emission. A new variant is a new layout with no migration
   (ADR 0096).
  Done: Tests: the command creates, resizes and removes one, the document round-trips the new
   kind, an unknown kind is a readable load error, picking returns its id, and the emitted
   power to radiance conversion has a unit test; the traced image against analytic irradiance
   is Y2's test, not this one; `cargo xtask ci` is green.
  `files: crates/model/src/light.rs,crates/scene/src/lib.rs,crates/engine/src` — `b039a5d`

- `[x]` **Y4** the finished image is not noisy, and the filter proves itself against a reference
  Why: At the sample counts a workshop waits for — 128 to 256 per pixel — a naive tracer is
   visibly grainy, and a denoiser is the difference between a catalogue image and a test chart.
   The reference project measured its a-trous filter at about a third off the error at 8 spp
   and recorded where the filter stops paying and starts smearing; shipping one without our own
   numbers would repeat the mistake that project documents.
  Shape: Per-pixel variance tracked by the sample loop, an edge-avoiding à-trous filter of three to five
  levels guided by the primary hit's albedo, shading normal and camera distance, and adaptive
  retirement once a pixel's relative error falls under a threshold. No bloom and no saturation: a
  catalogue image is graded in the print pipeline, not in the renderer.
  Done: Tests: at 128 spp the denoised image is measurably closer to the converged reference
   than the raw one, with both RMSEs written into the note; at 4096 spp the filter moves the
   image by under one code value RMS, which rules out a permanent blur floor; a 2 mm band on a
   1000 mm panel keeps its edge; `cargo xtask ci` is green.
  `files: crates/final/src` — `703cbb5`

- `[x]` **Y7** a board, a band and a handle take their colour, decor and metal from a record, not from three placeholders
  Why: app/src/scene_build.rs draws a panel from one of three placeholder tones, a band from
   one grey constant and a handle as matte paint. Y3 gave the frame the ability to carry a
   material and left the mapping unwritten, so the viewport and the final render show something
   the workshop does not buy, and they disagree with the catalogue record on the first order.
  Shape: One function turning a record's material into Drawable::color, Surface and Decor: a
   panel's board from its material record, a band from its own, hardware as a conductor with
   its finish's roughness, and a glass front as a dielectric pane with the thickness and the
   tint its record names. A record with no material keeps the placeholder tone, because a
   workshop that has not filled the catalogue must still see a board and not a black rectangle.
   The mapping lives where the frame is built, so the viewport and the tracer read one answer;
   exposure and the filmic curve stay the command's settings.
  Done: Tests: a panel with a striped decor shows the stripes along the item's grain direction
   and a rotated item turns them; a banded edge takes its banding's colour and an unbanded one
   the decor's; a handle renders as metal in the viewport's frame and in the tracer's image; an
   item that names no decor renders a flat colour rather than black; cargo xtask ci is green.
  `files: app/src/scene_build.rs,crates/scene/src/lib.rs,app/src` — `7a66fe6`

- `[x]` **Y8** materials live in one portable file in the workshop's settings, and their pictures are files beside it
  Why: Y3 taught the frame to carry a decor and the tracer to draw it, and nothing authors one:
   a shop has no place where a material is edited once and referenced by its boards. A format a
   session invents from scratch will not be the one a joiner uses, so it takes the commonly
   accepted shape: a material library, as in V-Ray and Blender, a portable file with a folder
   of pictures beside it.
  Shape: A new materials crate (L2) beside catalog: the record with a base colour, a decor
   (file, how many millimetres one image width covers, quarter turns of grain), roughness,
   metallic, ior, transmission and absorption; a stable id, a revision and the library as a
   whole. The library is one portable file in the workshop's user settings beside the settings
   file (library.json) with an atomic save and a readable refusal for every refusal, and a
   textures folder beside it: a picture is an ordinary file at a relative path that a person
   replaces and the program re-reads, without the hash pinning part documents use (ADR 0149),
   because a decor is replaced and not versioned. The shell hands the frame a snapshot the way
   it hands it the directory's, and the crate is registered in xtask's layer map and in
   PROJECT.md in the same change. The channels are exactly the ones the shader reads: no field
   nothing draws.
  Done: Tests: a library round-trips through its file with every channel; a duplicate id, an
   empty name, a decor with no size and a picture that is missing are refusals a person can
   read, never a panic; a replaced picture changes the frame's decor without restarting the
   program; three boards of one material copy neither its texels nor its record; cargo xtask ci
   is green.
  `files: Cargo.toml,xtask/src/main.rs,PROJECT.md,app/src` — `c207d61`

- `[x]` **X136** the row was too twitchy, its pitch stood at the far end, and the overlay key leaked to a shelf
  Why: The row of «Равномерно» was too sensitive to place a small count, its pitch run stood at
   the far end of the row instead of where the maker looks, and choosing a wall with
   «накладная» and then a shelf or a post carried the mounting into a class with no face over
   the frame, so the click refused.
  Shape: hand_count follows a curve and settles on six points of screen travel between changes,
   so the small counts are easy to leave and the feel is the same at any zoom or niche size;
   the pitch run is drawn between the two neighbours nearest the hand with its number standing
   off the run; PanelBuild::can_overlay keeps «накладная» for the wall alone and drops it when
   the class changes.
  Done: Tests: the count climbs a board at a time and half the travel names a handful, a twitch
   moves nothing, the pitch run reads the gap nearest the hand, and a wall's overlay key is
   dropped when a shelf or a post is chosen. cargo xtask ci is green.
  `files: app/src/fill_gizmo.rs,app/src/document.rs,crates/ui/src/editor/fill.rs,crates/ui/src/editor/cards.rs,crates/ui/src/editor/tests.rs,crates/ui/src/node_actions.rs,docs/decisions/0242-a-gaps-field-stands-on-its-arrow-and-a-tools-choices-are-its-menu.md` — `9106caf`

- `[x]` **X135** the row's count is calm in the near half, whole millimetres and a drawn pitch
  Why: The live row of U128 still cannot hold one board in the middle of a void: the count grew
   from the first pixel, and the owner's gesture (K3) keeps the whole near half calm and grows
   the number only past the count-1 board. Its numbers are fractional where a maker reads whole
   millimetres, the pitch between two boards is not drawn at all, and pinning one end of the
   row makes the other field dead.
  Shape: hand_count: the calm zone is the near half plus half a board (the count-1 board
   centred in the void), and the count grows from the count-1 board's far face to the far wall,
   normalised by that screen extent so the gesture is the same in a big void and a small one.
   fill_row: every space whole millimetres with a constant pitch, the leftover of the division
   in the last space that is not pinned; FillRowAsk loses the hand's span and takes start:
   Option<f64> and count: usize. The row draws the pitch between two neighbours as a thin grey
   dimension. The two end fields of a row keep working whichever was typed last.
  Done: Tests: the middle of the void is one board, the near half changes nothing and the far
   half grows the count to what fits; a row's spaces are whole millimetres with the leftover at
   the free end; pinning the far gap then typing the near one moves the row; the pitch run is
   on the plates. cargo xtask ci is green.
  `files: crates/model/src/project/fill.rs,app/src/fill_gizmo.rs,app/src/document.rs,app/src/frame_tests.rs,crates/ui/src/distance.rs,docs/decisions/0242-a-gaps-field-stands-on-its-arrow-and-a-tools-choices-are-its-menu.md` — `a810da5`

- `[x]` **X134** the row filled the whole void at once and the hand must name its count
  Why: The live row of U128 filled the whole void as soon as «Равномерно» was ticked, which is
   not the gesture the owner described: the pointer is meant to name how many boards the row
   holds, nearer the middle fewer and nearer the wall more, and a twitch of the mouse must move
   nothing.
  Shape: hand_count(ratio, most, last): one board at the middle of the void and every board
   that fits at its wall, ratio read from the hand's travel in the void's own screen extent
   (Document::row_ratio), with a whole step of dead band around the count in force. A typed
   count wins and a typed zero gives the number back to the hand.
  Done: Tests: the middle asks for one board, the wall for the most, a twitch inside a step
   moves nothing and a whole step does; a frame test hovers two places and reads two counts; a
   typed count wins and a zero returns the hand's number. cargo xtask ci is green.
  `files: app/src/fill_gizmo.rs,app/src/document.rs,app/src/frame_tests.rs,docs/decisions/0242-a-gaps-field-stands-on-its-arrow-and-a-tools-choices-are-its-menu.md` — `f7a048e`

- `[x]` **X133** the gap runs were painted under the model and the row needed a click
  Why: U128 shipped and the owner opened it in the window: the gap arrows were invisible, and
   «Равномерно» did nothing until he clicked, after which a stack of boards lay on top of each
   other. Both are defects of the frame rather than of the plan: the runs were painted where
   they were measured, before the viewport image, so the model covered them, and the row needed
   an anchoring click nobody asked for.
  Shape: The runs are kept as screen values and painted in the late pass over the model: one
   painter, wide amber, a tick on the part's plane and one head on the obstacle. The row is
   live: follow_row keeps it on the ghost the pointer measured, plan_row shares the free length
   so the air at the near wall is the air between the boards, one click commits the batch, and
   a typed count claims the void. The count is a reading beside the hand and a row in the
   inspector, and Escape leaves the tool.
  Done: Tests: the live row exists with no click and keeps the same air at both ends; a typed
   count spreads it without writing; one click writes the whole row as one undo entry; Escape
   leaves the tool and writes nothing; the shots the gate writes show the runs and the row.
   cargo xtask ci is green.
  `files: app/src/document.rs,app/src/fill_gizmo.rs,app/src/frame_tests.rs,crates/ui/src/tool_card.rs,crates/ui/src/scrub.rs` — `acb19f1`

- `[x]` **U128** the fill's choices are the operation's context menu and a measured gap is a field on its arrow
  Why: The fill's four choices and its two gap fields ride in a card anchored at the pointer:
   the anchor is taken on the gesture's first frame and cleared the moment the card vanishes,
   so a maker chasing it loses both the field and the choice, and the two gaps — distances to
   the walls that stop the board — are drawn as a 1 pt grey run with no heads while the same
   measurement on a carried piece is an amber dimension. The owner asked (2026-11-24): the
   choices belong to the operation's own context menu, the numbers belong on the arrows, and
   that arrow grammar serves every distance field in the program.
  Shape: node_actions::Entry gains checked: Option<bool> and show draws the tick left of the
   label, in one column, with a right gutter so a long word never reads as cropped; while the
   fill is armed the viewport popup is the operation's menu alone — class, build, the
   «Равномерно» toggle and the mounting that only a wall offers — 150 pt wide, and the node's
   rows stay in the tree. DistanceFields::show_in_scene draws the fill's two gaps as plates in
   the middle of their runs, and one painter (Document::paint_dimension) replaces gap_fields'
   hairline and paint_gap_arrow's double head: amber helper ink, 3 pt, one head on the
   obstacle, a tick on the part's own face, dimmed while the hand is elsewhere. A row's pitch
   is a thin coaxial run read aloud and never typed, and the count is a plate with a × beside
   the hand. The tool card keeps sizes alone. ADR 0242 supersedes the card part of ADR 0119 for
   these two cases and extends ADR 0161 to the fill.
  Done: Tests: the popup draws the tick left of the label and only the operation's rows while
   the fill is armed; one painter serves the fill and the carry at one ink and width; a typed
   gap pins its face and the plate moves with the run; the count plate follows the hand; Enter,
   Tab and Escape keep their meanings; the inspector still mirrors the gaps; cargo xtask ci is
   green.
  `files: app/src/document.rs,app/src/fill_gizmo.rs,crates/ui/src/distance.rs,crates/ui/src/node_actions.rs,crates/ui/src/tool_card.rs,crates/ui/src/inventory.rs,crates/ui/src/editor/fill.rs,crates/text/src/messages.rs,app/tests/scenarios.rs,docs/decisions` — `37e5b8d`

- `[x]` **U126** a panel is drawn by points in space, and the third point already fixes the plane
  Why: The owner: a point tool that names points in space, the first three fixing the plane, as
   many points as the maker wants, the ring finished by a checkbox; and, refined, two tools
   rather than one — a board by three points, which builds the standard four-corner panel, and
   a board by n points, which is finished by the checkbox, so a count above four only ever
   commits from there. Today a board is born from a niche or drawn as a ring on a work plane
   (furniture.panels.contour), so a board lying on a leaned face, or between points taken on
   different faces, cannot be drawn at all: the work plane is chosen before the first point,
   which is the wrong order for this tool. The class the board takes is the role its plane
   implies, because there is no niche here to name it.
  Shape: One cell, furniture.panels.points, whose method list holds the two tools the owner
   asked for. Three points: the first two are one edge and the third fixes the width, its
   perpendicular distance from that edge in the plane, so the fourth corner is computed, drawn
   as a ghost from the third click and the board commits on the third click — a true rectangle,
   which classify_outline calls a standard panel, and the only way the program makes a standard
   board out of a plane it was given. N points: the first point starts the ring, the second
   gives the direction, the third fixes the plane, every later point is projected onto it, and
   the card's Finish checkbox or Enter closes the ring as it stands, so three points give the
   triangular contour panel and n points an n-gon; more than four points only ever commit
   through it, which is the owner's simplification. The points come from the snap resolver, not
   from a work plane, so the first click may stand on a face, an edge or a corner, and the
   plane is the one the first three points span — collinear points are refused with the
   sentence the card shows, never a plane guessed from the first two. The class a created board
   carries is the role its plane implies, from the rule of its own task, and a menu key
   overrides it, so three clicks on a leaned side give a post without asking. Commit is one
   panel.create carrying the ring and the class, one undo entry. Ruled out and recorded in the
   ADR: a modifier (Enter for four corners, Shift+Enter for three) makes the same three clicks
   mean two things and hides one meaning behind a key; one tool with an optional finish on the
   third point asks the maker to guess which commit they are in; a method row says it out loud
   and the cell's pinned method remembers it (U74).
  Done: The cell arms from the Furniture tab and takes points anywhere through the snap
   resolver, the plane fixing on the third point; the three-point method turns three clicks
   into a rectangle whose fourth corner is the ghost and whose classification is a standard
   panel; the n-point method closes three points into a triangular contour panel and n points
   into an n-gon, and a fifth point never commits without Finish; the created board carries the
   role its plane implies and a menu key overrides it; collinear points are refused with a
   message, not a panic; one click chain is one undo entry; Escape drops the ring and leaves no
   node and no revision; cargo xtask ci is green.
  `files: crates/ui/src/editor/drawing.rs,crates/ui/src/editor/creation.rs,crates/ui/src/toolbars/spec.rs,crates/ui/src/tool_card.rs,crates/engine/src/panel_cmds/panel.rs` — `4a30e8c`

- `[x]` **U125** evenly spreads a row of boards from the first one, and the count is what fits
  Why: The owner: with the cursor moving along the panel plane's normal in the positive
   direction the number of panels grows and their spacing stays even, the count moving on a 1
   mm quantum; typing the side distance to the neighbour fixes that distance and leaves the
   remainder at the far end; the count is never more than the boards that fit without crossing,
   whatever the niche allows. Nothing today makes more than one panel per click, and the niche
   already answers the span the row needs.
  Shape: One operation, designed before it is coded (design-operation). Intent: a maker fills a
   section with N equal boards in one gesture. Input: the fill is armed, the evenly key chosen;
   the first click creates the board under the pointer and holds it as the row's anchor, the
   hand moving along the panel plane's normal then names the span, and every 1 mm of travel
   re-plans the row, so the count steps on whole millimetres; a second click commits and Esc
   drops the row. The plan is a pure query beside fill_plan (Project::fill_row): the count is
   the last board whose near face does not cross its neighbour and whose far face is inside the
   span, and the span is the niche's free length unless the hand names a shorter one. Feedback:
   every board's ghost draws at once, the count and the two side distances live in one plate at
   the hand (ADR 0119), and the status bar names the count. A typed side distance fixes the
   gap, the row keeps its pitch from the anchor and the leftover span stays free at the far
   end. Commit is one session batch (J4), so the whole row is one undo entry. Edge: no open
   product, a span narrower than one board, a gap wider than the span, and a pinned gap that no
   longer divides the niche all answer with the sentence that says which.
  Done: A drag along the normal gives the same count as Project::fill_row answers and never
   crosses the boards; a 1 mm move changes the count by at most one; a typed gap keeps the
   pitch and leaves the remainder at the far end; the row commits as one undo entry and one
   Escape restores the document; a cancelled row leaves no node and no revision; the ghost and
   the created boards are the same outlines; cargo xtask ci is green.
  `files: crates/model/src/project/fill.rs,crates/engine/src/session.rs,crates/ui/src/editor/fill.rs,app/src/fill_gizmo.rs` — `610ab58`

- `[x]` **U124** an overlay front panel lies over the frame's face with a lap all round, and the lap is the factory's number
  Why: The owner: a wall is the frontal panel inscribed in the area, and the overlay wall is
   that board laid over the frame — placed from the niche's start point by one thickness, its
   sizes grown by a lap all round, one lap default out of the project's settings (the factory's
   numbers, 14 mm usually). N28 answered the earlier question the other way — the tool creates
   the plain frontal fill and the mounting is a property edited later — and the owner has now
   made the mounting a creation key, so the board needs a placement rule and a lap, neither of
   which the fill has: FillRequest carries a point, a pair, a mode, a thickness and a free-axis
   position, and the outline is the section itself.
  Shape: A mounting on the created part, chosen at creation: inset, which is today's fill, and
   overlay, which grows the frontal section by a lap on each of its four edges (the owner's
   answer: all four), clips the grown section by whatever stands proud of the face so the lap
   runs over the frame's edge and never over a part that is in the way, places the board one
   thickness off the niche's start point along the normal so it covers the frame's face instead
   of filling the opening, and stores the four laps on the panel so the card can edit them. The
   clip reads the same part boxes the fill already stops at, so the lap ends on the part's own
   edge rather than being buried in it, and a begun board whose section the clip empties is
   refused with a sentence. The lap default is a project value, not a workspace one: the
   settings section of the scene file (crates/project/src/lib.rs) carries the factory's
   numbers, whose home is O2's standards file, and until that file lands the build falls back
   to 14 mm and plan/debt.md records the flip. The fill grows a FillRequest mount field and one
   test that names the plane it places on, because the owner's rule — start minus the thickness
   — is one sentence and the sign is only settled by the assertion. The card gains a mounting
   row and one lap field per edge; the ADR says the lap is document data and the default is the
   project's.
  Done: A 600 x 720 niche with an 18 mm board and a 14 mm lap gives a 628 x 748 board whose
   inner face lies on the niche's start plane and whose body stands proud of the frame's face;
   a part standing in front of that face clips the lap to the part's own edge and the board is
   never buried in it; one click is one panel.create and one undo entry; the four laps are
   stored on the part and the card edits them; a project file without the setting answers 14 mm
   and says so in plan/debt.md; an inset board is unchanged by the new field; cargo xtask ci is
   green.
  `files: crates/model/src/project/fill.rs,crates/model/src/project/niche.rs,crates/engine/src/panel_cmds/panel.rs,crates/project/src/lib.rs,crates/ui/src/panel_card.rs` — `68bab1d`

- `[x]` **U123** the Panels group is three cells, and what a panel becomes is chosen on the part
  Why: The owner: from the Panel group remove the separate buttons that create a post, a shelf
   and a wall, and keep Panel, Panel by contour, Panel by points. The three class cells are one
   gesture with a different class — the cell differs only in the class whose fill trait names
   the size pair (ADR 0099), they share both build rows and the ghost — so the ribbon asks the
   person to name the class before the part and grows a cell per class. The class is fixed at
   creation and stays: a created part's role cannot be changed (the owner, 2026-11-24), so the
   interface offers the class once, before the click, and nothing rewrites it afterwards; the
   build and a repeat count have no home of their own (ADR 0110 put the build in the cell, the
   count does not exist).
  Shape: The group becomes furniture.panels.panel, furniture.panels.contour and
   furniture.panels.points, whose method list carries three points and n points from its own
   task. The panel cell has one method list: Fill in the niche, the empty-space fill whose
   class picks the section pair, and Rectangle, a plain board drawn on the work plane and then
   sized in the card. The contour cell does not change. The post, shelf and wall cells, the
   FILL_POST_SHAPE, FILL_SHELF_SHAPE and FILL_WALL_SHAPE rows and the ids they pin retire, and
   a ribbon.pinned_variants entry naming a retired id loads as no pin. The niche cell
   furniture.panels.void leaves the ribbon too: the owner counts it as an information tool, a
   query over the void's shape and coordinates that gives the interface nothing, so the
   probe.void atom keeps its V binding, its row in ATOMS and the product's context menu, and
   the fill keeps reading it (ADR 0118) — the group is three cells and nothing else. What a
   panel becomes is one creation menu: the class (Post, Shelf, Wall and, from its own task,
   Overlay wall), the build (Rectangle or the niche shape — the word stays niche) and the count
   (evenly, from its own task). The class a new part is born with is the role its plane
   implies, from the rule of its own task, and a key of the menu overrides it before the click.
   Before the click the keys are the tool card's rows (ADR 0119); after it only the build is a
   key of the part, through one new command panel.build.set, which rewrites the mode from the
   same niche in one undo entry and refuses a node that is not a panel — a created part keeps
   its role, so no command writes the class of a part that exists. ADR 0110 is superseded by
   one record that says the cell is the object and the build is its property.
  Done: The Furniture tab draws the panel and the contour cells and no post, shelf or wall cell
   and no niche cell; the retired ids are gone from the ribbon map, the inventory, the
   pinned-variant table and the tests that walk the method lists; the niche still answers from
   ATOMS, its key and the product's context menu, and a fill plans from it; the card offers the
   class and the build before the click, and the context menu offers the build after it because
   a created part keeps its role (the owner, 2026-11-24); a new part is born with the role its
   plane implies and a menu key overrides it before it exists; panel.build.set rewrites the
   build from the same niche in one undo entry, re-derives the outline and refuses a non-panel;
   a stale pin is dropped on load; the context menu is one Popup declared in the module that
   owns it; cargo xtask ci is green.
  `files: crates/ui/src/toolbars/spec.rs,crates/ui/src/toolbars.rs,crates/ui/src/editor/fill.rs,crates/engine/src/panel_cmds/panel.rs,crates/ui/src/node_actions.rs` — `e17d1ad`

- `[x]` **N32** a panel's role is the plane it lies in, and the two 45-degree ties are decided
  Why: The owner: every panel needs its role — post, shelf, wall — and the role is decided by
   the angles the plane lies at: a plane nearer the vertical is a post, one nearer the horizon
   a shelf, and the frontal one a wall; at the disputed 45 degrees the shelf wins, and 45
   degrees against the frontal position is a wall. Today a class is a creation parameter and
   nothing derives one: panel.create takes a class, no command writes it after the click, so a
   board drawn by points on a leaned face, a rectangle drawn on a sloped panel or a contour
   ring has no role to carry and a maker would have to type one.
  Shape: One function in model beside classify_outline — the role a plane implies: take the
   panel's face normal in its parent's frame, measure its inclination to the horizontal, and
   answer shelf when the plane is at or below 45 degrees from the horizontal (the tie included,
   the owner's rule), otherwise take the vertical family: a normal within 45 degrees of the
   frame's X axis is a post and anything else is a wall, the tie going to the wall. Every
   normal answers exactly one of the three, so a test walks a sphere of normals and asserts a
   partition, and the two 45 degree cases are asserted on their own. Consumers: the creation
   paths that have no niche — the by-points tool and a rectangle drawn on a plane — write the
   derived class into panel.create; the niche fill keeps naming its class, because the class is
   what picks the section pair (ADR 0099); the card shows the role the part carries and the
   class picker overrides it through node.property.set, which already owns the reserved class
   key. One record carries the rule, the frame it is measured in and the two ties, because the
   tie-breaks are a decision and not a rounding.
  Done: A sphere of normals partitions into the three roles with no gap and no overlap; a
   vertical side plane answers post, a horizontal plane answers shelf and a frontal plane
   answers wall; exactly 45 degrees to the horizontal answers shelf and exactly 45 degrees from
   the frontal answers wall; a board drawn by three points on a leaned face is born with the
   class its plane implies and the card shows it; an explicit class passed to panel.create
   still wins; the class picker can change it afterwards in one undo entry; cargo xtask ci is
   green.
  `files: crates/model/src/panel/classify.rs,crates/engine/src/panel_cmds/panel.rs,crates/ui/src/editor/drawing.rs,docs/decisions/README.md` — `25801c2`

- `[x]` **X132** the wardrobe recipe still writes a raw placement for a part the typed create could name
  Why: X117 gave the surface a typed create, but the wardrobe recipe — the document every
   scenario starts from — still builds its standard parts from a raw `panel.create` with a
   hand-written quaternion, so the recipe a model reads still teaches the shape the typed
   command replaced.
  Shape: Each standard part in the recipe names its type and its base corner, so the recipe
   carries a word a person understands instead of four numbers, and the scenarios keep their
   numbers because the stance is the same one they hand-wrote.
  Done: The recipe's shelf, post and wall parts are dispatched as `panel.create.standard`, and
   `app/tests/scenarios.rs` still asserts the same sizes, the same world boxes and the same
   finding-free inspection.
  `files: app/tests/recipes/wardrobe-800x460x2200.jsonl,app/tests/scenarios.rs` — `f70556f`

- `[x]` **X129** file rewrites a whole reference file, so an append-only body that lost entries destroys them without a word
  Why: Observed: a body handed to held three entries, and the write replaced five hundred lines
   of accepted debt with thirty-eight; the gate passed, because an entry is free text and a
   file that lost half of them reads as a shorter file. Expected: a reference file that is
   append-only refuses a body that drops an entry already in it. Suspected cause: validates the
   body it is given and never compares it with what it replaces, so the only evidence of a
   deletion is a diff nobody was shown.
  Shape: A reference file the plan calls append-only (debt, and questions alongside it) is
   written only when every entry it holds is in the new body; a refusal names the entries that
   would leave, and a whole-file rewrite stays the reset a person asks for with a flag.
  Done: A body that omits an entry the file already holds is refused with that entry's opening
   words, and a body that adds one is written (one unit test over ).
  `files: state-contract/src/cli/write.rs,plan/debt.md` — `eacb414`

- `[x]` **X122** the panel offers Send while the agent works, so a running turn cannot be stopped
  Why: Measured 2026-11-22 while fixing X108: with a turn in flight and no gesture, a headless
   frame draws `Send` and never `Stop`, while `Chat::is_busy()` is true and
   `App::gesture_in_flight()` is false in the same frame. `App::assistant` passed
   `gesture_in_flight()` as the `busy` the panel read, `Chat::field` picked the Stop button
   from that flag, and `Chat::body` drew the working line from `is_busy()`, so the two halves
   of the panel disagreed about what was happening; the row said Send exactly while the turn
   ran, and pressing it did nothing because `Chat::begin` refuses a second turn. Measured again
   2026-11-23: `7b9007f` made the row follow the turn, and what the entry still owed was its
   caret clause, an assertion that the field stays typable while a turn runs and a test that
   presses the panel's own Stop.
  Shape: The row follows the turn, not the gesture: `is_busy()` chooses Stop where Send was, and a
   gesture only postpones the next message without ever choosing the button. The field stays
   enabled while a turn runs — the owner's decision of 2026-11-23, so a person composes the next
   message instead of waiting for the answer — and it takes the caret the frame the panel opens,
   so the first key typed is the message and not a viewport shortcut. The assistant's own key
   still closes the panel while the field owns the keyboard.
  Done: A frame test opens the panel on `Ctrl+J`, asserts the caret stands in the field, that the first
   key typed reaches it and that the same key closes the panel; a backend that never answers
   holds a turn in flight, the panel draws Stop and not Send, the field stays typable, and a
   click on Stop ends the turn and draws the stopped line; a carried piece with no turn in flight
   still draws Send. `cargo xtask ci` is green.
  `files: app/src/chat.rs,app/src/main.rs,app/src/shortcuts.rs,app/src/frame_tests.rs` — `d05b1f6`

- `[x]` **X121** a standard view does not centre the scene, so top and side show a corner instead of the model
  Why: Owner report 2026-11-21: "когда жму на виджете вид сверху или сбоку, то вид не
   центрируется на центр сцены". Measured: `Layout::apply_preset`
   (`app/src/view_layout.rs:318`) writes the direction and, for a standard preset, the
   projection - and nothing else - because ADR 0049 says a preset keeps the target, the
   distance and the projection; the view widget path (`view_layout.rs:375`, `look_from`) does
   the same. So the target is whatever the view had before, and in this tab that is the empty
   scene origin, so top and side frame a corner with the wardrobe hanging out of it. A maker
   coming from Blender numpad or a view cube expects a standard view to centre the model, and
   the older X119 is what put a meaningless target behind it.
  Shape: A standard view centres the scene: the preset writes the direction, the projection and
   the target, and the distance frames the scene bounds in that direction, keeping the size the
   person had chosen when they had already framed this view by hand. ADR 0049 records the
   exception it makes to "a preset moves the direction only", so the next reader does not
   reinstate the old rule.
  Done: A frame test asks for the top view of a model standing away from the origin and asserts
   the model bounds are inside the frame and its centre lands on the view centre; a test
   asserts a view the person framed by hand keeps its size through a preset; a test asserts
   orbiting after a preset keeps the new target.
  `files: app/src/view_layout.rs,docs/decisions/0049-the-viewport-toggles-its-own-projection.md,crates/scene/src/camera.rs` — `1dcca49`

- `[x]` **X131** the assistant window cannot be made taller, so a long answer stays cut off
  Why: Owner report 2026-11-23: «окно чата невозможно изменить по вертикали» — the assistant
   window's height does not follow a drag, so a long answer stays cut off inside a short panel
   and the person cannot read the whole of it without scrolling a strip the height of
   TRANSCRIPT_HEIGHT.
  Shape: The panel's height is the person's: the transcript takes whatever the window has and
   the window keeps the size the drag gave it, so a taller window shows a taller transcript and
   a short one keeps its minimum.
  Done: A frame test drags the window's bottom edge, asserts the height grows, and asserts the
   transcript's drawn height follows it while the window's own width stays as it was.
  `files: app/src/chat.rs` — `1e58c34`

- `[x]` **J26** a simple request feels long because nothing says what the agent is doing
  Why: The owner says a simple request takes long and the panel does not say what the agent is
   doing. The OpenAI backend waits for one whole completion, the panel shows one static
   "working" line, and the only feedback is the final answer.
  Shape: Show the elapsed seconds, the call count and the current step (checklist and last
   command) while a request runs; then stream the answer with SSE and draw it as it arrives.
   Stop stays at the call boundary. The prompt already asks for a few sentences; the panel
   shows the work instead of a spinner.
  Done: A request in flight shows elapsed time and the current step; a streaming answer appears
   in pieces; Stop ends at the next call; a test drives a scripted stream and a frame test sees
   the progress line; `cargo xtask ci` is green.
  `files: app/src/chat.rs,crates/mcp/src/openai.rs,crates/mcp/src/chat.rs,crates/text/src/messages.rs` — `b52ae53`

- `[x]` **X120** switching an orthographic view to perspective can drop the camera at the distance cap, and the wheel cannot bring it back
  Why: Owner report 2026-11-21: "когда переключаю с орто на перспективу, камера отлетает далеко
   и я не могу приблизиться, она словно движется по микрометрам вперёд". Measured:
   `Camera::toggle_projection` (`crates/scene/src/camera.rs:250`) computes `distance = height /
   (2 * tan(fov/2))` and then silently clamps it with `MAX_DISTANCE_MM`, which is 1 000 000 mm,
   so the promise its own comment makes - "the distance that shows the same height" - is broken
   without a word. An orthographic height left at the scale of a large scene (2 200 000 mm
   here) lands the perspective camera at the cap, a kilometre from a 2.2 m wardrobe. The wheel
   is a fixed ratio per point (`ZOOM_PER_SCROLL_POINT = 0.004`, `app/src/document.rs:3150`), so
   coming back from a kilometre takes about twenty-eight notches and reads as movement by
   micrometres.
  Shape: The switch keeps the frame it promises: the visible height is preserved, and when a
   height cannot be shown in perspective the view refits the scene or says why instead of
   clamping silently. The wheel step follows how far the camera is from the scene, so a distant
   camera returns in a few notches while a close one keeps its fine step; `frame all` stays the
   explicit escape.
  Done: A test switches a large orthographic height to perspective and asserts the visible
   height at the target is unchanged, or that the answer says the view was refitted; a test
   zooms from a kilometre and asserts the scene fills the frame inside a bounded number of
   notches; a test asserts no projection switch leaves the camera clamped at the cap.
  `files: crates/scene/src/camera.rs,app/src/document.rs,app/src/view_layout.rs` — `47da4f4`

- `[x]` **X119** the view is fitted once on an empty scene, so a build is framed from 1.2 m at its corner and the orbit pivots off the model
  Why: Owner report 2026-11-21: "когда вращаю сцену, она вращается странно, словно ось камеры
   смотрит куда-то, но не в центр, ощущение, что сцена убегает от маленького поворота", and
   "почему-то вращается сама камера", and "не хватает инструмента приблизить всё, чтобы
   уместить всю сцену". Measured: the camera is fitted once, when the tab opens
   (`app/src/document.rs:474`, `home_camera(scene_bounds)`), and an empty scene has no bounds
   centre, so `home_camera` answers `Camera::default()` - target at the origin, distance 1200
   mm. Nineteen commands then built a 800 x 460 x 2200 wardrobe and nothing refitted it: the
   model is framed from 1.2 m at its base corner, so the orbit pivots on a point that is not
   the model and a small drag throws it out of view. `frame_all` exists and recomputes the fit
   on a key (`app/src/document.rs:2543`, `view.projection.frame-all`, F), but nothing says the
   view was left behind, so the person reads it as a camera that moves by itself. The same
   stale target is why a standard view does not centre the model (X121) and why the
   orthographic height was left at the scale of the earlier oversized build (X120).
  Shape: The view remembers whether a person framed it: while it did not, a rebuild that takes
   the model outside the current frame refits and the status bar says so, and once the person
   frames or orbits by hand the view is theirs and stays. `frame all` remains the explicit act
   and gets the place a person looks for it among the view controls.
  Done: A frame test builds a part far outside the frame and asserts the view refits, and that
   a view the person moved is left alone; a test asserts the orbit target is the framed bounds
   centre; the frame-all control is reachable from the view controls and by its key.
  `files: app/src/document.rs,crates/scene/src/camera.rs,crates/ui/src/inventory.rs` — `64edc50`

- `[x]` **X117** a panel placed by a command can hang its origin above its own geometry, and the anchor rule lives only in the fill tool
  Why: Owner report 2026-11-21: "почему у вертикальных панелей ось находится вверху? первый
   угол это низ". Measured: the first wardrobe placed every upright panel with a quarter turn
   about +Y (`[0, s, 0, s]`), which maps the panel local +X onto world -Z, so the zero corner
   landed at the top of the board (z = 2182) and the part grew downward. The model states the
   other rule in three places - ADR 0082, ADR 0083 and the fill stance in
   `crates/model/src/project/fill.rs` (`from_rotation_y(-FRAC_PI_2)`, base face first) - but
   `panel.create` takes a placement as it is, and neither the schema nor any check says which
   corner of the finished board the origin is. The rule therefore lives only in the fill tool.
  Shape: The anchor rule is a property of the part, not of the tool that made it: a panel
   created by a command has its origin at a corner of its base face, decided once for every
   command that creates a part, so the horizontal and the upright placement cannot disagree
   about which end is the origin. The fill stance then stops being the only place the rule is
   written.
  Done: A test creates each of the three types by command and asserts its zero corner sits at
   the point, its class is the type's and the world box's lowest point is that corner's height;
   a test asserts each type's length axis is never turned downwards; a panel built by the typed
   command and one built by the fill tool name the same rotation, because both read one stance
   table.
  `files: crates/engine/src/panel_cmds,crates/model/src/project/fill.rs,crates/model/src/placement.rs` — `b685681`

- `[x]` **J25** the program knows its providers and lists their models instead of asking the person for a header
  Why: The owner asked the program to know its providers and models, as SolidCraft does: a
   preset fills the address, a Go endpoint routes by model family, and the model list comes
   from the endpoint. X124 removed the raw header field; this task makes the knowledge a
   product surface instead of a free-text endpoint.
  Shape: A provider preset table on the *Assistant* page — OpenCode Go, OpenCode, DeepSeek,
   OpenAI, Ollama and LM Studio, six rows of a name and a base URL — that writes the address
   into the field the person still types in (*Other address* clears nothing), and a model list
   read from `GET {base}/models` with a picker that writes the chosen id. The row is derived
   from the field (`AssistantSettings::preset`), so a pinned choice cannot disagree with the
   address. Measured 2026-11-23: the gateway's families are real wires but every family serves
   every model, so the OpenAI wire stays and the family matrix is debt, not this task; the key
   keeps its two homes. ADR 0235 amends ADR 0189: provider names are data.
  Done: A preset fills the address and the field stays the person's own; a model the endpoint
   listed fills the model field; the Go preset's address is the one the wire routes on and
   carries the session header the person never types; the assistant settings section carries no
   header and no key; a test covers the preset table, the list parser (both envelopes, a
   refusal, an empty list) and the listing's own request; `cargo xtask ci` is green.
  `files: crates/mcp/src/openai.rs,crates/ui/src/settings.rs,crates/text/src/messages.rs,app/src/model_list.rs,app/src/frame_tests.rs` — `577232e`

- `[x]` **X128** a batch of thirty-nine steps moves the revision by fifty-three, so one operation cannot be told from one command
  Why: Observed by the acceptance run over the channel: thirty-nine steps of one batch moved
   the revision from 8 to 53, and the answer does not say how many edits it made. Expected: a
   batch is one operation a person takes back with one undo, so the document moves once and the
   answer says so. Suspected cause: each landed command bumps the revision on the batch's
   working copy, and the install keeps the last number, so the count of commands is visible
   where the count of operations is meant.
  Shape: Decide that one batch is one revision, install the copy with the original revision
   plus one, and have the batch answer carry the entries it left beside the revision it moved
   to; the alternative — documenting that a command writes two changes — leaves the invariant
   unobservable from outside, which is why the run could not check it.
  Done: One batch of thirty-nine steps leaves the revision one higher than it found it, and the
   answer says one entry (one unit test on Session::batch).
  `files: crates/engine/src/batch.rs,crates/engine/src/session.rs,crates/mcp/src/report.rs` — `8853fbb`

- `[x]` **X116** a part kilometres outside its product is not a diagnostic, though the domain says it is
  Why: Measured 2026-11-21: 14 panels placed a thousand times away from where they belonged -
   translations up to 2 182 000 against a 800 x 460 x 2200 envelope - and `query diagnostics`
   answered an empty list for every one of them. docs/domain/products.md §2 promises the
   opposite: "A child may poke out. It is a diagnostic - «деталь выходит за габарит изделия» -
   not a silent resize and not a rejected edit". `crates/engine/src/diagnostics.rs` checks
   materials, the core and machining only, so the one check that would have caught a whole
   build being wrong said nothing, and the mistake survived a full build, a cut list and a
   hand-written overlap check.
  Shape: The diagnostic the domain already names: a child whose derived bounds lie outside its
   product envelope is one issue naming the node and the axis it leaves by, in the same answer
   that lists the panel problems; a part flush with a face and a part a millimetre past it are
   different sentences, and a part inside reports nothing.
  Done: A test puts a panel outside the envelope and asserts the issue names the node; a test
   asserts a part inside reports nothing; the wardrobe fixture reports nothing on all 14 parts.
  `files: crates/engine/src/diagnostics.rs,crates/model/src/project/query.rs,docs/domain/products.md` — `63c1852`

- `[x]` **X115** a placement is millimetres while the sizes beside it are micrometres, and nothing on the surface says which is which
  Why: Measured 2026-11-21: one command takes two unit systems and says so nowhere.
   `panel.create` carries `nominal_size` as `Length` - integer micrometres - and
   `placement.translation` as floating-point millimetres, which `crates/model/src/placement.rs`
   states in its own module comment ("the only place where placement coordinates meet
   floating-point millimetres"). The published schema shows `format: double` for the
   translation and says no unit, while `Length` next to it says micrometres, and AGENTS.md §4.3
   says every physical size is a `Length`. A caller that reads the rules writes micrometres in
   both and gets a wardrobe a thousand times its size: measured, a 2200 mm wardrobe built with
   micrometre translations spanned 2 200 000 mm, no query complained, and the render asked for
   a 3 585 601 mm camera distance. The mistake is invisible in the answer, which echoes the
   numbers back as given.
  Shape: The unit travels with the value, decided once for every command that takes a
   placement: either the translation enters the surface as `Length` like every other length and
   the model converts at its own float boundary (where the module already says the conversion
   belongs), or the schema states millimetres in the field description and the answer echoes
   the placement it stored, in the unit the caller sent. Not both, and not silence.
  Done: A test dispatches a panel with its translation as `Length` and asserts the panel sits
   at the millimetres the caller meant; a test asserts the schema of every length-shaped field
   of `panel.create`, `node.placement.set` and `product.create` states its unit; a document
   authored through the surface and read back agrees on every coordinate.
  `files: crates/model/src/placement.rs,crates/engine/src/panel_cmds,crates/mcp/src/tools.rs` — `861f1d8`

- `[x]` **X130** the assistant's no-key test reads the developer's own environment, so the gate fails on a machine that is configured
  Why: Measured 2026-11-23 in this checkout: `cargo xtask ci` fails at test in an ordinary
   developer shell. `a_workspace_with_no_key_answers_the_sentence_instead_of_asking`
   (`crates/mcp/src/openai.rs:987`) builds `OpenAi::new(endpoint, None)` and expects the no-key
   sentence synchronously, but the backend reads `Z3L_AGENT_KEY` from the process environment
   (`openai.rs:94`), and with the variable set it posts to 127.0.0.1:9 on the worker instead,
   so `take()` answers `None` and the test panics with "the answer is there at once". The same
   tree passes with `env -u Z3L_AGENT_KEY`, so the gate is green only on a machine whose owner
   has not configured the assistant it belongs to.
  Shape: The key source is a value the backend is constructed with rather than the process
   environment read inside it: the test names an empty folder and an absent variable, and the
   refusal is asserted without touching the environment another test in the same process can
   see. The pure `key_from` tests stay as they are, and a test asserts the refusal both with
   and without the variable set.
  Done: `cargo xtask ci` is green in a shell where `Z3L_AGENT_KEY` is exported, and the no-key
   test passes in that shell and in one without it.
  `files: crates/mcp/src/openai.rs` — `73308d6`

- `[x]` **J24** each tab has its own assistant conversation, backend and undo space
  Why: The owner asked that every tab have its own agent and its own space. The document and
   session are already per tab, but `Chat` is one field on the shell, so the conversation,
   backend and turn are shared by every tab. Switching tabs keeps the same conversation and can
   steal the turn.
  Shape: Move the chat into the tab payload (or a tab wrapper): each tab owns its conversation,
   backend, turn, edit scope and session id. The settings, consent list and panel position stay
   workspace-level; the panel draws the active tab. A background turn pauses (its request stays
   in flight) until its tab is active, so switching never loses an answer; the shell applies
   settings to every tab.
  Done: Two tabs hold two conversations and two backends; a message sent in one is not in the
   other; switching tabs neither drops nor mixes the turn; the panel draws the active tab;
   settings changes reach every tab; the existing chat tests are updated; `cargo xtask ci` is
   green.
  `files: app/src/main.rs,app/src/chat.rs,app/src/tabs.rs,app/src/frame_tests.rs` — `6a0cbc0`

- `[x]` **P27** a `file` write of `plan/map.md` is checked against the copy on disk, so a stale row lands
  Why: `check_text` reads `plan/map.md` from the workspace it is handed instead of from the
   text being written, so `cargo xtask file plan/map.md --stdin` validated the old map and
   wrote a row naming `crates/mcp/src/openai.rs` before that file existed on the branch. The
   next verb then refused, and `--repair` cannot fix it: the write that would needs the same
   stale copy to compute the same violation (J14).
  Shape: The reference files enter the checked plan the way the notes already do — `map`,
   `debt` and `questions` as text supplied by the change, read from the workspace only when the
   change does not touch them — so a write is checked against the tree it produces, not against
   the one it replaces.
  Done: A test writes a map row naming a path the workspace does not hold and the write is
   refused with the row named; the same row written beside a tree that holds the file passes.
  `files: state-contract/src/lib.rs,state-contract/src/cli/write.rs,state-contract/src/validate.rs` — `7463bdf`

- `[x]` **P28** a stream checkout cannot keep its own session note, because the primary leaves it uncommitted
  Why: Measured 2026-11-23 (J15): the primary ran `task start J15`, which wrote
   `plan/BACKLOG.md` and `plan/SESSION.agent.md` into its own working tree and committed
   neither. From the `stream/agent` worktree the same task's `cargo xtask task step J15 --now …
   --resume …` answers `cannot read plan/SESSION.agent.md: No such file or directory`, so the
   session working the task can never keep its own note true. AGENTS.md §6.2 promises the
   opposite — "the stream keeps that note true from its own worktree with `task step`" — and
   `own_task_refusal` in the tool allows exactly that verb. Suspected cause: the note is a
   working-tree file of another checkout, and a stream sees only what is committed on its
   branch, so an uncommitted start cannot reach it.
  Shape: Two shapes. (a) `task start` writes the note and the primary commits it before the
   stream merges `dev` in, so the note travels as history from the moment it exists. (b) `task
   step` writes the note from the backlog entry when it is absent, filling the four fields the
   gate requires, so the verb never fails on a file another checkout owns. (b) keeps one writer
   and needs no extra commit; (a) keeps the note in history and is the smaller change to the
   tool.
  Done: From a `stream/<key>` checkout with no `plan/SESSION.<key>.md`, `task step` on the
   stream's own live task answers and `cargo xtask plan` passes; a `state-contract` test covers
   the absent note; `cargo xtask ci` is green.
  `files: state-contract/src/cli/write.rs,state-contract/src/cli/mod.rs,AGENTS.md` — `0b1d00f`

- `[x]` **J16** a parameter refusal repeats the payload and never says what shape to send
  Why: Measured 2026-11-21: a `params` value that arrived as a JSON string was answered
   `invalid parameters for product.create: invalid type: string, expected struct
   ProductCreate`. The sentence repeats the payload, names a Rust type a caller cannot see, and
   never says that `params` must be an object. The tool schema declares `params` as free-form,
   so a caller may legitimately send a string and be told nothing it can act on.
  Shape: The refusal names the field and the shape to send, in the words the caller used, and
   the schema for `params` states that it is an object whose keys a command own schema
   describes.
  Done: A test sends a string where an object belongs and asserts the refusal names the field
   and the shape; a test sends an object with an unknown key and asserts the key is named.
  `files: crates/mcp/src/report.rs,crates/mcp/src/tools.rs` — `de989a9`

- `[x]` **J29** the chat reads the schema, the scene and the catalogue, so a model builds instead of guessing
  Why: The panel's model had two tools and no parameter schema: six refusals out of eight
   answers on a cabinet recipe, each one taking the whole batch back. Its own calls never
   entered the history either, because this model's content is null and the wire replayed the
   words alone, so it planned the same build again; and a turn ended only on a reply with no
   call, so a model that always calls one ran to twelve requests.
  Shape: The wire offers command_list, query and inspect, answered by mcp::reads::MessageDoor
   over the same functions the tool server publishes; the conversation keeps one assistant
   message per answer with its tool_calls and one tool message per answer, tied by the wire's
   id; a turn ends on an answer that names no call; a repeat of a landed batch is answered
   instead of run again; query gained materials, the workshop's catalogue. ADR 0232 supersedes
   J14's ruling.
  Done: A turn that reads a schema and then dispatches lands its batch, and the history it
   reads back holds its call and the answer tied by the wire's id (unit test over Scripted);
   the panel and a foreign client read one command_list answer, byte for byte (unit test over
   MessageDoor); query materials answers a row per record with the id a command takes and its
   thickness (engine test).
  `files: crates/mcp/src/chat.rs,crates/mcp/src/openai.rs,crates/mcp/src/reads.rs,crates/mcp/src/tools.rs,app/src/chat.rs,crates/engine/src/read.rs,crates/engine/src/guide.rs,docs/decisions/0232-the-chat-offers-the-tools-the-door-publishes.md` — `c877192`

- `[x]` **J28** the parameters a caller sends inside a string are parsed instead of refused
  Why: command_run answered «invalid type: string …, expected struct ObjectCuboidCreate» for
   params sent as a JSON string: the data was right and only the envelope was wrong, and the
   sentence named nothing the caller got wrong about the command.
  Shape: RunRequest::params and StepRequest::params read the string form by parsing it, and
   leave a string that is not JSON alone so the command still names exactly what it received.
  Done: A run and a batch step whose params is a JSON string dispatch the value the string
   encodes, and a string that is not JSON still reaches the command as itself (one unit test).
  `files: crates/mcp/src/tools.rs` — `c877192`

- `[x]` **J27** the panel draws Stop while the turn runs, so the agent can be stopped
  Why: A person watching «the agent is working» had no button to stop it: the panel took the
   shell's gesture for the turn's own state, so a working turn drew Send and a click on it was
   refused in silence.
  Shape: Chat::field reads the two facts where each one lives: the turn (Chat::is_busy) decides
   Send or Stop, and the gesture the shell hands in only postpones the next message.
  Done: A frame with a turn in flight draws Stop and never Send, and an idle panel draws the
   opposite (one frame test).
  `files: app/src/chat.rs,app/src/main.rs,app/src/frame_tests.rs` — `c877192`

- `[x]` **X127** the model guesses the placement shape and builds one box from nine bodies
  Why: A request for one cube spent the turn's calls on four refusals (`size_um`, missing
   `placement`, missing `rotation`, a map where an array belongs, length 3 where 4 belongs),
   then created nine bodies and hit the 12-call limit. The request held the static guide but
   not the shape of a `placement`, and the prompt did not say a box is one body.
  Shape: The guide gains a `placements` row with the object shape, both arrays, the identity
   and the rule that it is not a bare array; the system prompt states the same and that one box
   is one `object.cuboid.create`, never one body per face. Tests hold the guide shape and the
   prompt line.
  Done: The guide and the system message state the placement object and the one-box rule; a box
   no longer needs a guessed schema; the prompt line is asserted in the request test; `cargo
   xtask ci` is green.
  `files: crates/engine/src/guide.rs,crates/mcp/src/openai.rs` — `c0d5a63`

- `[x]` **X126** the panel cannot copy the conversation, and Stop leaves the answer in flight
  Why: The owner could not stop a turn and could not hand the conversation to a reader without
   retyping it. The panel had a Stop in the field, but OpenAI inherited the trait's no-op
   cancel, so the worker answer was still the turn's; the transcript had no copy affordance and
   the working line did not say which request was in flight.
  Shape: A Copy button beside Send puts the transcript in the system clipboard with each
   speaker named; the working line names the request number; OpenAi implements cancel by
   dropping the answer in flight, so the turn ends on the frame the person presses Stop. The
   copy sits in the field row, so the panel keeps the height it opens at.
  Done: Stop ends the turn on the next frame and the in-flight answer is discarded; the panel
   shows the request number; Copy writes a speaker-labelled transcript; a test proves the
   copied text and the cancellation; `cargo xtask ci` is green.
  `files: app/src/chat.rs,crates/mcp/src/openai.rs,crates/text/src/messages.rs` — `c0d5a63`

- `[x]` **X125** the model asks for an id and units the window already knows, and the person gets questions instead of a cube
  Why: The model asked the owner for the root id, for the side order and about micrometres
   before it would create a cube. The request held the static guide and no live scene, and the
   prompt told it to ask. `object.cuboid.create` already takes the root as parent and one
   command creates the box, so the missing fact was the id, not a command.
  Shape: `engine::scene_brief` reads the root id, the open product and a bounded node list; the
   shell sets it on the conversation before each message and the OpenAI request appends it to
   the system message. The prompt states the house convention: millimetres in width × depth ×
   height, convert to micrometres silently, a free body belongs under the root, act on the
   numbers and ask only what neither the brief nor the convention answers.
  Done: The system message carries the live root id and the conventions; a frame test sees them
   in the stub request; a message can create a cuboid under the root without asking; the
   engineer test names the root and the open product; `cargo xtask ci` is green.
  `files: crates/engine/src/guide.rs,crates/mcp/src/openai.rs,crates/mcp/src/chat.rs,app/src/chat.rs` — `7f95005`

- `[x]` **X124** a gateway that routes on a header makes the person configure the provider
  Why: The go gateway answered 400 MissingSessionID while the same curl worked: it routes on
   `x-opencode-session`, and the app asked the person to configure that header in Settings. A
   provider quirk is the program's knowledge, not a user field; the owner met the raw field and
   asked for it to disappear.
  Shape: Remove the extra-headers field and its settings schema. Recognise an OpenCode Go
   address by name and path, keep one stable id per chat and send it as `x-opencode-session`;
   another endpoint is sent no such header. The refusal already carries the provider's
   sentence, so a new quirk that the program does not know is readable. Provider presets and a
   model picker stay for the next task.
  Done: No settings field asks for headers; a Go endpoint receives the chat's stable session
   header; a plain endpoint receives none; the key is never sent as a header; `cargo xtask ci`
   is green.
  `files: crates/mcp/src/openai.rs,crates/ui/src/settings.rs,crates/text/src/messages.rs,app/src/chat.rs` — `7f95005`

- `[x]` **X123** the Delete key does nothing while the assistant panel is open
  Why: The owner could not delete an object with Delete after a chat. The shell counted
   `chat.open` as a modal, and the modal gate skips every shortcut, so Delete, Save and Undo
   did nothing while the assistant panel was open. A frame test with the panel open and one
   tree row selected reproduces it.
  Shape: The panel is a window, not a modal: it keeps Escape and the tool keys for
   `handle_keys`, but the shell shortcuts (Delete, Save, Undo, tab keys) run whenever no text
   field has focus. A focused chat input still owns its keys.
  Done: Delete removes a selected node while the assistant panel is open; the existing one-node
   and multi-selection Delete tests still pass; a regressed panel cannot silence the shell
   keys; `cargo xtask ci` is green.
  `files: app/src/main.rs,app/src/frame_tests.rs` — `7f95005`

- `[x]` **J23** a gateway that routes on a header answers 400, because the client sends none and drops the provider's reason
  Why: The owner's go endpoint answered 400 in the panel while the same curl worked: the curl
   sent `x-opencode-session`, the app sent no such header. Measured against the endpoint with a
   fake key: without the header it answers 400 `MissingSessionID`; with it, 401 `Invalid
   credential`. The panel showed only "answered HTTP 400" because the body was discarded, so
   the reason was invisible. The wire has no way to add a header.
  Shape: The Assistant settings gain an optional `Name: value` per-line header field, sent on
   every completion; `Authorization` is refused because the key keeps its two homes. The field
   is data, so no provider name enters the code (ADR 0189). A non-2xx status is read before it
   becomes a sentence: the provider's `error.message`, folded and capped, reaches the panel;
   the key never does. The testkit stub keeps the headers it read and can answer a status, so
   both promises have a test.
  Done: A typed header reaches the request through the page, the shell and the backend; a 400
   shows the provider's own sentence in the panel; `Authorization` is refused; the key is never
   in a refusal; `cargo xtask ci` is green.
  `files: crates/mcp/src/openai.rs,crates/ui/src/settings.rs,crates/text/src/messages.rs,app/src/chat.rs,crates/testkit/src/lib.rs` — `680c6bf`

- `[x]` **J22** an address that cannot be sent to is named before a message leaves, and the assistant page leads with it
  Why: The owner pasted a URL into the address that was already in Settings and the only answer
   was the endpoint's 404; the field accepted it and the panel said "no model" or sent it.
   Measured: the stored value was two URLs joined (`https://…/openaihttps://…/openai/v1/v1`),
   the single address answers 401 and the doubled one 404, so the program sent exactly what it
   held. A beginner has no way to tell a base URL from the completion URL, and the page led
   with the agent process.
  Shape: The settings rule names the clause under the field and `endpoint_to_ask` returns none
   while it stands: one absolute http(s) address, no second scheme, a host, no
   `/chat/completions`. The Assistant page leads with the address, puts the process under an
   advanced heading, states what happens next, and widens the modal and its fields so a long
   URL is visible. The panel repeats the clause instead of the generic "no model" sentence.
   Provider presets stay out: ADR 0189 forbids a provider name in a type, a match arm or a
   default, so that is an owner question.
  Done: A doubled or otherwise unusable address is named in Settings and in the panel and sends
   nothing; a local and a cloud address still pass; the page is taller and its fields fill the
   column; a headless frame test sees both sentences; `cargo xtask ci` is green.
  `files: crates/ui/src/settings.rs,crates/text/src/messages.rs,app/src/chat.rs,app/src/main.rs` — `9576f93`

- `[x]` **J21** an https endpoint panics on the request thread, because ureq defaults to Rustls and nothing selects native-tls
  Why: Filed from the owner's run: `https://opencode.ai/inference/openai/v1` with a model never
   answered, and the panel read "the assistant's request ended without an answer". The log
   carries ureq's panic `uri scheme is https, provider is Rustls but feature is not enabled:
   rustls`. The workspace enables `native-tls` (ADR 0189), but ureq's `TlsProvider` defaults to
   Rustls and is never selected automatically, so every https endpoint killed the worker thread
   and closed the answer channel.
  Shape: `OpenAi::new` builds the shared agent with
   `TlsConfig::builder().provider(TlsProvider::NativeTls)`; a test reads the agent's own config
   and asserts the provider, so the missing selection fails before a request; a live probe
   against an https host ends in an HTTP sentence, not a panic.
  Done: An https endpoint is reached and reports a reply or an HTTP status, never the TLS
   panic; the regression test passes with the provider set and fails without it; `cargo xtask
   ci` is green.
  `files: crates/mcp/src/openai.rs` — `642f73f`

- `[x]` **J15** command_list answers in short rows, and a schema only for the id that was asked
  Why: Measured 2026-11-21: one `command_list` answer is 40 151 tokens, because every command
   carries its full JSON Schema with its doc comments inline. A reader that cannot hold the
   answer slices it, and a sliced schema reads as a fact: one session saw `sphere` and `cone`
   in `PrimitiveShape`, stopped at the slice and concluded the registry has no box at all,
   never seeing `object.extrude.create`.
  Shape: The list carries one short row per command (id, label, what it creates, whether it
   runs here, one sentence of refusal) and the full schema is answered for one id on request,
   from the same registry table. A test asserts the list stays inside a byte budget and that
   the per-id answer is byte for byte the schema `command_run` validates against.
  Done: A test asserts the list answer is under the budget and holds every command id; a test
   asserts the per-id schema equals the one the run refuses against; an unknown id is a refusal
   naming the ids that exist.
  `files: crates/mcp/src/tools.rs,crates/mcp/src/server.rs` — `20abaaa`

- `[x]` **J14** the OpenAI-compatible backend, its consent screen and the key's two homes
  Why: ADR 0189 names the wire and the key, and J7 ships only the scripted backend: no HTTP
   client, no consent screen and no key handling exist, so a person cannot talk to a real model
   yet.
  Shape: The OpenAI-compatible client behind ChatBackend in `crates/mcp` (`ureq` plus the OS
   TLS, one counted `openssl-sys` exception proven by a test over the resolved graph), a worker
   thread so no frame waits, the consent card naming what leaves the machine and remembered per
   endpoint, `Z3L_AGENT_KEY` then `agent-key` at `0600` and never `settings.json`, and the
   endpoint and model as settings data with no provider name in code.
  Done: A test with a local stub server runs a turn end to end and asserts one undo entry and
   that changing `base_url` and `model` alone reaches the stub; the key is found in the
   environment and in the file, and a log line, an error sentence and `settings.json` never
   carry it; the first request of an endpoint asks for consent once and a cleared consent asks
   again; `xtask layers` passes with the vendored-feature test green.
  `files: crates/mcp/src/openai.rs,crates/mcp/src/chat.rs,crates/mcp/Cargo.toml,app/src/chat.rs,app/src/main.rs,crates/ui/src/settings.rs,crates/text/src/messages.rs,crates/testkit/src/lib.rs,xtask/src/main.rs` — `2bb4426`

- `[x]` **J13** an agent task is the acceptance test, and the five scenarios are the milestone
  Why: ADR 0193: the five scenarios in the owner's words are the milestone's definition of
   done, and a tool surface can pass every unit test and stay unusable — wrong units, a refusal
   nobody can act on, an answer of nine hundred lines.
  Shape: One integration test that starts the server the way a client does, plays the model
   with a scripted fixture and runs the five scenarios: build a cabinet 800 x 2200 x 560, check
   it, make it 900 wide, copy it and change the doors, put it in a niche 820 x 2140 x 580.
   Every assertion goes through `inspect`, the file or `render_preview`, never into the
   document directly. The first scenario has a recorded form already: the wardrobe in
   `app/tests/recipes` (38 commands, its own scene, its own catalogue rows) is what a correct
   build looks like, so the test drives the server to that document and compares the cut list
   rather than the transcript.
  Done: The five scenarios pass, each asserting one undo entry per turn, the count of mutating
   calls and that `undo` restores the document the scenario started from; the scripted model
   needs no network and no key; the scripted model reads nothing from this repository - only
   the tool schemas, the answers and the refusals - because a released build ships no prose
   (J19); `cargo xtask ci` is green.
  `files: app/src/main.rs,Cargo.toml,crates/engine/src/session.rs` — `f1d4f04`

- `[x]` **J11** an agent process owns the model loop and reaches the window over the same channel
  Why: ACP is the second backend ADR 0186 and ADR 0188 name, and it is how a person uses an
   agent they already run: the process owns the model loop, the editor owns the document and
   the tools.
  Shape: A backend that starts a configured command, speaks ACP over its stdio and hands it the
   channel endpoint and token; the conversation is rendered from the protocol's own messages;
   the tools stay the server's, so a process cannot do more than the panel that started it.
  Done: A test with a scripted ACP process runs one turn and asserts one undo entry and the
   panel's rendering of a tool call and its refusal; a process that dies mid-turn leaves the
   document as the last completed batch left it.
  `files: app/src/main.rs,crates/text/src/messages.rs` — `c426c9f`

- `[x]` **J10** a preview shows what the agent built, without a device on the client
  Why: ADR 0193 asserts a scenario through `render_preview`, and ADR 0028 keeps a viewport out
   of the assistant unless a person asks for one; nothing renders without a device today, so a
   headless test and a remote client have no way to see what they built.
  Shape: An offscreen render of the session's scene to an image the tool returns and the panel
   shows, sized by a parameter and capped in bytes and in size; the renderer stays `render`'s
   and the device stays the shell's, so `mcp` asks for a frame it is handed rather than owning
   a `wgpu` context.
  Done: A test renders the golden scene at two sizes and asserts both dimensions and a
   non-empty body; a request with no session is a refusal; the byte cap and the size cap are
   enforced, and no request can start a download of a scene larger than its cap.
  `files: crates/mcp/src,app/src/preview.rs,crates/render/src/lib.rs,crates/final/src/image.rs,app/src/main.rs` — `fa133fb`

- `[x]` **J9** the inspector finds the seven mistakes, and the model explains them
  Why: ADR 0191 fixes seven findings because the expensive mistakes in a workshop are a shelf
   that does not fit, a rail through a door and a part longer than the sheet — and a model
   cannot be trusted to see them. A rule can, and a rule can be tested with a fixture that
   fails before it passes.
  Shape: One pass returning `Finding { code, severity, nodes, text, suggested_commands }` for
   `envelope_out`, `body_overlap`, `shelf_fit`, `rail_place`, `edge_band`, `door_gap` and
   `sheet_fit`, every number read from the workshop profile and each rule reusing the
   derivation that owns its answer. It is exposed as `inspect` on the tool surface and as a
   list the panel shows; the model explains it and never computes it.
  Done: Seven fixture pairs — one scene that finds each code and one that does not — pass;
   every finding names document ids and carries a command list; changing one profile value
   changes that rule's verdict and no other.
  `files: crates/model/src/project,crates/engine/src/session.rs,crates/param/src` — `f842b17`

- `[x]` **J19** the tool surface carries the words a released agent has: the sides, the units and the class names, because no README ships with the binary
  Why: The owner, 2026-11-21: "как будет решать задачу понимания агентом о чём речь, когда
   человек говорит о левой и правой стороне? когда выйдет релиз, у него не будет readme и
   других инструкций". Measured: the four tools carry every word an agent gets at release -
   `command_list` publishes a JSON Schema built from the types and their doc comments, and
   `command_run`, `command_batch`, `query` and `ui_inspect` publish answers and refusals - and
   none of them names a side: `Side` and `OpeningView` live in `crates/model/src/side.rs`, the
   class rows with their names and fill axis pairs live in `crates/model/src/class.rs`, and
   both reach a caller only through this repository. A session with the binary alone therefore
   has coordinates and nothing else, which is how the first wardrobe came out mirrored (X118),
   built at a thousand times its size (X115) and standing on the wrong end (X117).
  Shape: The surface is the dictionary, because a released build ships no prose: every word a
   caller must know to be correct travels with the tool that needs it. The sides are one answer
   about the document - front +Y, up +Z, left +X with the face each one is, for the open
   product - the class rows answer with their names and axis pair so a shelf and a post are
   10.11 and 10.10 and a door 10.20, units are stated on every length field, and a refusal that
   sees a caller put a part on the wrong side says which axis the side is. A command that means
   a side takes the side, not a coordinate.
  Done: A test plays a scripted caller that reads only the tool schemas and the answers - no
   file of this repository - and resolves "слева пять полок, справа штанга" into parts on the
   sides the model names; a test asserts every schema that takes a length states its unit and
   every schema that takes a side spells the frame; a test asserts the refusal for a side that
   cannot exist names the axis.
  `files: crates/mcp/src/server.rs,crates/model/src/side.rs,crates/model/src/class.rs` — `ceb9119`

- `[x]` **X114** a caller over the channel cannot save the scene it changed, so an agents work lives only in a dirty tab
  Why: Measured 2026-11-21: every batch over the window channel answers `"write": "window",
   "written": false`, and ADR 0005 and ADR 0188 keep it that way on purpose - the tab is dirty
   and the persons Save is the write. An agent that built a wardrobe therefore owns nothing it
   made: the document lives in one dirty tab, and a closed window loses it. The owner asked for
   an agent that works without a person, and saving is the one step only a person can take
   today.
  Shape: The channel can save the scene it changed, through the same writer the headless server
   already uses (`SceneSink`), with the persons act where a path is not decided yet: a save to
   the open path, or a refusal naming why it cannot, and never a silent write into a new file.
  Done: A test saves a scene over the channel and asserts the file reads back with the revision
   the answer named; a test asserts a scene with no path refuses the save with a sentence that
   says what to do; a test asserts no batch writes a file unless the caller asked for the save.
  `files: crates/mcp/src/server.rs,app/src/main.rs,crates/mcp/src/tools.rs` — `067bb27`

- `[x]` **X112** a created frame is closed, so the first part after it is refused
  Why: Owner report 2026-11-21: after a frame is created it is closed, and the owner had to say
   so twice. Measured: `product.create` created node 3 of an empty scene and the very next
   question answered `open_product: null`, so `query niche` refused with `the point is outside
   every product` and `panel.create` stayed disabled - a part is born only inside the open
   product (ADR 0098). ADR 0100 says a frame is created, opened and drawn, so the create step
   and the open step are one act for a person and two for a caller. A caller has to ask whether
   the frame it just made is open, and the answer is no.
  Shape: Creating a product leaves it open, in one act, as ADR 0100 words it: the frame is
   made, opened and ready for the first part, so a sequence of commands works without a person
   in between. A caller still reads the open product from the answer rather than assuming it.
  Done: A test creates a product over the channel and asserts `open_product` names it, then
   creates a panel inside it without any other step; a test asserts that opening another
   product closes the first, because one product is open.
  `files: crates/engine/src/product_cmds.rs,crates/engine/src/session.rs,crates/mcp/src/server.rs` — `5253024`

- `[x]` **N37** the three fill cells have no command, so only the window can make a post, a shelf or a wall
  Why: Measured 2026-11-21: `furniture.panels.post`, `.shelf` and `.wall`
   (`crates/ui/src/toolbars/spec.rs:936`) are `ToolKind::Fill { class: VERTICAL_PANEL |
   HORIZONTAL_PANEL | BACK_PANEL, mode: Fit }`: the gesture measures the niche under the
   pointer (`Project::niche`) and dispatches one `panel.create` with the outline, the size, the
   placement and the class. The registry holds no fill id, so a caller that is not the window
   has to rebuild the measurement itself and hand-write a placement with a quaternion for every
   part, which is the arithmetic the three cells exist to remove; a copy of that arithmetic can
   also disagree with the ribbon about the class axis pair.
  Shape: one fill command for a caller: the parent, the point, the class and the mode in, and
   the measured part out; the niche measurement stays where it is in `model`, so the ghost, the
   report row and the command read one void. Session notes: the command is a caller's door, not
   the ribbon's — the three cells keep their gesture and write its ghost through
   `panel.create`, because the ghost is planned through the person's sight while a command
   measures every part in the way (the reason is in `plan/debt.md`). The open product moved
   from the command to the interface (ADR 0226), which is what lets a caller write into a
   closed frame at all, so X112's premise is gone. The dry run is the session's own, not a
   command parameter.
  Done: a test fills an empty cabinet with a post, a shelf and a wall through `panel.fill` and
   asserts each class, the documented stance and the void's own size; a second test pins the
   free place and shows the class's word made unique; a dry run names the part it would make
   and writes nothing, and the same step then makes that part; a point outside every product is
   the query's own sentence; a void of another product, a class whose traits carry no fill pair
   and a workshop with no board are each refused and record no history.
  `files: crates/engine/src/panel_cmds,app/src/fill_gizmo.rs,crates/ui/src/toolbars/spec.rs` — `47af686`

- `[x]` **X111** the window paints nothing until the pointer enters it, and a served command waits for that pointer
  Why: Owner report 2026-11-21: after a command was dispatched over the window channel nothing
   appeared; the cube showed up only when the pointer was moved onto the window. The document
   had already changed — the tree reported node 2, the revision had moved to 1 and the tab was
   dirty — so the frame the person saw was the old one. The same wait explains the measurements
   filed before: a dry run took 83 s and 53 s, the landing call 196 s, while the queries
   answered in about a second, and the answer to the landing call was `the window did not
   answer: it is busy with a gesture no assistant may interrupt`. The window repaints on input,
   so a call from the channel waits for a pointer event that only the person brings.
  Shape: A batch that lands from the channel asks for a frame in the same call instead of
   waiting for the next input, and the answer comes from the frame that landed it; the request
   path states which frame answered it. A headless session has no pointer at all, so the wait
   must not exist there either.
  Done: A frame test dispatches a command with no input event and asserts the scene was rebuilt
   and a repaint was requested in the frame the call returned; a timing test asserts a served
   call answers without any pointer event and inside a budget written beside it.
  `files: app/src/main.rs,crates/mcp/src/server.rs,crates/mcp/src/chat.rs` — `e689433`

- `[x]` **P25** two plan writers in one checkout race, and the gate calls the result correct
  Why: Measured 2026-11-21: two `cargo xtask task add` writes started in parallel in one
   checkout both read the same backlog, both computed the next free id (X107) and the last one
   to write replaced the other entry; the plan gate then reported `plan: ok` because nothing
   was duplicated or missing by its rules, and the lost entry had to be filed again by hand.
   The tool did take `plan/.lock`, but only inside `apply`, after the verb had read the backlog
   and computed its id: the lock serialised the two renames and nothing before them, and the
   cycle a writer owns is read, splice, validate, write.
  Shape: One writer per checkout enforced by the tool, not by the rule text: a lock file beside
   the plan that a write takes for its read-modify-write cycle and releases, and a second
   writer that waits or refuses with a sentence naming the lock.
  Done: A test starts two writes on one root and asserts that both land (or one is refused with
   the lock named) and that neither entry is lost; a test asserts the lock is gone after a
   normal write and after a refused one.
  `files: state-contract/src/cli/write.rs,plan/BACKLOG.md` — `bc65ddc`

- `[x]` **X110** nothing answers what a body is, so a caller cannot check what it built
  Why: Measured 2026-11-21: right after a body was created, `query box` answered `node 2 is not
   a product; box reports the box a product reserves`, and no other query reports the bounds,
   the size or the mesh of an object. An agent that has just built a 200x300x600 body cannot
   read back what it built; only the screen shows it, and the agent has no screen.
  Shape: One query answers a node own box in the frame the answer names: a panel, a body, a
   product and a container alike. `box` keeps its product meaning and the new answer is not a
   second spelling of it.
  Done: A test builds a body, a panel and a product and asserts the box each one answers,
   including a turned node; a node with no geometry is a refusal the reader can act on.
  `files: crates/mcp/src/server.rs,crates/model/src/project/query.rs` — `645ef9c`

- `[x]` **X108** the assistant window grows by itself while it is open
  Why: Owner report 2026-11-21: after the chat window was opened it slowly widened by itself,
   with no drag and no resize. `Chat::show` sets `default_size`, `min_width(WIDTH)` and
   `resizable(true)` while the transcript and the field ask for the width their own content
   reports, so the host can grow frame after frame. Not reproduced in a test yet; the
   observation comes from the owner looking at the open panel.
  Shape: Reproduce it headlessly first: drive an `egui::Context` with a long transcript line
   and a long input for a hundred frames and compare the window rect of the first frame with
   the last. The fix is whatever the measurement names; a guess at a width is not accepted
   before the number exists.
  Done: A frame test opens the panel, feeds a long transcript line and a long input, runs a
   hundred frames and asserts the window rect is the same in the first and the last frame; the
   note records the rect the tree draws today.
  `files: app/src/chat.rs,crates/ui/src/theme.rs` — `e29e269`

- `[x]` **X107** a batch that landed answers as a refusal, so no caller can tell a write from a lost call
  Why: Measured 2026-11-21: `object.extrude.create` over the window channel created node 2 (the
   tree reports it, the revision moved from 0 to 1, the tab became dirty) and the answer was
   `the window did not answer: it is busy with a gesture no assistant may interrupt`. Nothing
   in the answer says the edit landed, so a caller that retries builds a second body, and a
   caller that trusts the refusal reports a failure that did not happen. The wait behind that
   sentence is the one X111 names: the window repaints on input, so a call from the channel
   waits for a pointer event, and the call gives up before the person brings one.
  Shape: The answer separates what landed from what is unknown: a call that changed the
   document reports the ids it created even when the window UI thread was busy with a gesture,
   and a call that moved nothing says so with the window own sentence and no created ids.
  Done: A test drives a served session whose door is busy and asserts the answer names what
   landed and what the caller must not repeat; a test asserts a refusal with no content change
   carries no created ids.
  `files: crates/mcp/src/server.rs,app/src/main.rs` — `b9c06f5`

- `[x]` **X106** the plan/build switch is reachable only by Ctrl+J, and a plan answer does not say where it is
  Why: Owner report 2026-11-21: there is no plan/build switch in the interface, and the owner
   could not find one. Measured: the assistant panel is opened only by `shortcuts.assistant`
   (`app/src/main.rs:1435`), bound to `Ctrl+J` (`crates/ui/src/inventory.rs:241`), and no menu,
   ribbon or palette row draws `assistant.open`. The registry answer carries `mode: plan` and
   the batch report leaves a caller to tell the person where the switch is; the owner found it
   alone, by accident.
  Shape: One row draws `assistant.open` where a person looks for a panel (menu entry, label,
   key and icon per place-capability), and the plan-mode answer states in one sentence that
   nothing was written and where the switch is; the switch itself stays the person act (ADR
   0190).
  Done: A frame test opens the assistant from the entry it belongs to and finds the two
   segments; a plan-mode answer carries the sentence naming the place and the key; a caller
   reading only the answer can tell a switch a person operates from a tool.
  `files: crates/ui/src/inventory.rs,app/src/main.rs,crates/mcp/src/report.rs` — `a7b81ad`

- `[x]` **X105** the parallelepiped is a ribbon gesture, and no command names it
  Why: Measured 2026-11-21: `model.primitives.cuboid` (`crates/ui/src/toolbars/spec.rs:731`) is
   a ribbon cell that arms `ToolKind::Body(DrawTool::Rectangle)`, and the registry has no box:
   `PrimitiveShape` (`crates/model/src/primitive.rs:327`) is `Sphere | Cone`, so
   `object.primitive.create` cannot make one. The closest command, `object.extrude.create`,
   takes a closed `Contour` of four segments with stable ids plus a height. A session asked for
   a 200x300x600 body found nothing by that name, read `panel.create` disabled (no open
   product), and built the wrong entity before it found the extrusion.
  Shape: Give the shape one name in the registry: either a `Cuboid` variant of `PrimitiveShape`
   carrying width, depth and height and accepted by `object.primitive.create`, or
   `object.cuboid.create` that builds the same body from three lengths. The ribbon cell then
   draws the command it arms (place-capability), so the word on the button and the id in the
   registry are one thing.
  Done: Tests: a cuboid built by command with three different sizes is one body with the
   expected bounds and one undo entry; a size outside the range is a typed refusal;
   `command_list` names the shape a maker reads on the cell.
  `files: crates/model/src/primitive.rs,crates/engine/src/object_cmds.rs,crates/ui/src/toolbars/spec.rs` — `400aac0`

- `[x]` **P24** the status block says `## Now` is empty while a stream works in it
  Why: Why: The session-start block says `-> Nothing is scheduled: `## Now` is empty, the
   backlog keeps the work` while a declared stream's own task sits in `## Now`. Measured in
   z3l-wt/render at `0d77dce`: `## Now` holds `[~] Y1`, the block prints that sentence, and the
   line under it lists the same `[~] Y1`. The sentence speaks for the plan's own stream — which
   is correct, no `app` task is scheduled — but names `## Now`, which is the whole file's
   section and is not empty. A reader who trusts the sentence looks for the work order in `##
   Next` and misses the task in progress.
  Shape: Shape: The sentence names what it is about: the plan's own stream, not the file's
   section (`Nothing is scheduled: no `app` task is in `## Now`, the backlog keeps the work`) —
   or the empty case says there is no task at all, and the stream rows below carry the rest.
   One string, the same in the block and in the gate's `NOTHING_SCHEDULED` prefix, with a test
   that puts a stream's `[~]` task in `## Now` and asserts the sentence is true of what it
   claims.
  Done: Done: A test renders the block for a plan whose `## Now` holds only a declared stream's
   `[~]` task and asserts the sentence does not claim `## Now` is empty; the gate's prefix and
   the block still agree; `cargo xtask ci` is green.
  `files: state-contract/src/status.rs,state-contract/src/lib.rs` — `2cdb1bf`

- `[x]` **X104** a union that simplifies a circle into one arc produces a ring the document cannot store
  Why: Observation: a union that meets a whole circle cannot be stored at all. With a drawn
   circle (four 90° arcs) and a disjoint rectangle, `contour.boolean.union` answers "ring 0 of
   a contour set is not a valid ring: a contour needs at least three segments, got 1"; the same
   happens with two disjoint circles and, from the scene, when a drawing carries a circle
   beside another ring. Expectation: a union of a circle and a shape is a drawing of two rings,
   and of two circles is two rings. Suspected cause, measured: `simplify_loop` merges
   consecutive pieces on one circle, so the four arcs become one 360° arc, and
   `Contour::assemble` refuses a ring of fewer than three segments — the boolean produces a
   ring the document cannot store.
  Shape: Keep a closed ring storable: either `simplify_loop` never merges a ring down to one
   segment, or a single closed arc is a legal contour. The second is the smaller rule and the
   one that names the shape honestly; the first keeps every stored ring looking like the figure
   it was drawn from. The test is the round trip of a stored one-arc ring through the file and
   the mesh.
  Done: A test unions a circle with a disjoint rectangle and stores two rings, another
   round-trips a one-arc ring through the file, and the union of two disjoint circles creates a
   drawing of two rings; `cargo xtask ci` is green.
  `files: crates/geom/src/boolean.rs,crates/model/src/contour.rs` — `5d9d89d`

- `[x]` **X103** a stored drawing with a joint gap the document allows is open to the geometry layer, so it cannot be combined and has no areas
  Why: Observation: a contour drawing that has been stored once is a dead operand. In
   /home/alx/cross.z3l (schema 31) the object "Пересечение 1" holds two rings whose consecutive
   segments miss each other by 4.6, 6.7, 10.1 and 12.4 µm — the rounding
   `ContourSegment::from_geom` does at storage, which the document accepts on `2 µm + radius ×
   1.746e-5` (ADR 0072). `contour.boolean.union` over those two rings answers "nothing to
   create: the rings do not meet, so nothing is left", and `object.area.extrude` answers "the
   point is not inside any area" for every point, because `partition_regions` starts with
   `union_regions`. Expectation: a joint the document accepts is a joint to the geometry layer,
   so a stored drawing combines and its areas are non-empty. Suspected cause, measured:
   `geom::boolean` welds vertices at `VERTEX_TOLERANCE = 1e-6` mm and never closes a joint gap
   of a few micrometres, and `model::Contour::to_geometry` builds the ring with
   `new_with_joint_tolerance` — so the ring is legal for the document and open for the boolean.
   A control probe with a 3 µm gap reproduces it: the same ring unions fine at 0 µm, loses its
   disjoint partner at 3 µm and leaves nothing when two such rings are unioned.
  Shape: One rule for a joint: the gap the document is allowed to store is the gap the boolean
   welds, so `collect_edges` welds at the operand ring's own joint tolerance instead of one
   nanometre — or the conversion closes the joint before the ring reaches the geometry layer,
   and then the boolean keeps its nanometre. The tested round trip decides which: every stored
   ring the document accepts must be closed for `union_regions`.
  Done: A test unions two rings whose joints are `2 µm + radius × 1.746e-5` apart and gets both
   pieces, another unions the two rings of the cross.z3l intersection and gets one object, and
   `object.area.extrude` on that object reaches both caps; `cargo xtask ci` is green.
  `files: crates/geom/src/boolean.rs,crates/model/src/contour.rs` — `47085b2`

- `[x]` **X101** an older scene file answers the schema sentence, not a field error
  Why: Opening `/home/alx/scene.z3l` (schema 27) with this build answers 'invalid scene JSON:
   missing field `tool` at line 117', not the schema sentence: the schema check lives in
   `ProjectWire::try_from`, but the tree is deserialized before it runs, so a file from an
   older layout fails on a field that did not exist yet and the one readable sentence ADR 0096
   promises never appears. Every schema bump makes this worse: 29 added a required field, so
   every older scene dies with a parse error.
  Shape: The schema number is read before the body is parsed: the document is deserialized into
   a value, `schema_version` is checked against the current one, and only then is the tree read
   into the typed document. A file with any other number answers 'unsupported schema version N;
   this build supports M' whatever its layout, and the same check guards the top-level
   envelope's `format` and `format_version`. The reader keeps one parse pass over the value, so
   the cost is one JSON tree, not two parses.
  Done: Tests: a document body with no fields at all but an older `schema_version` is refused
   with the schema sentence and not with a field error; the same file with the current number
   is refused with the field error, because the layout is genuinely broken; every existing
   scene-file test still passes and the golden still round-trips. `cargo xtask ci` is green.
  `files: crates/model/src/project/wire.rs,crates/model/src/project/mod.rs,crates/model/src/project/error.rs,crates/model/src/project/panel_cmds.rs,crates/project/src/lib.rs,crates/project/tests/scene_file.rs,docs/domain/scene-file.md` — `79795cf`

- `[x]` **X100** a contour set is extruded one body per ring
  Why: An intersection of three rings can leave two separate pieces, which the operation stores
   as a contour set, and nothing extrudes one: `object.path.extrude` takes a `Path`, so the
   Extrude cell goes off for a contour set and a maker who has just built a shape out of three
   drawings cannot turn it into a body. The same wall stops a union that leaves two pieces and
   any set a file carries.
  Shape: A set is extruded one ring at a time, into one body per ring, all in one command and
   one undo entry: the profile each body owns is that ring, its height is the typed height, and
   the created bodies land beside the set in its frame. The set itself is consumed like any
   other source; a set is never a single body with two profiles, because the kernel's extrusion
   takes one ring and a solid of two disconnected pieces is not a part a shop cuts. The cell
   enables on a set as it does on a ring, and the extrude's height stays the session's typed
   default. The alternative — refusing forever and waiting for G4's areas — leaves a result
   nobody can use.
  Done: Tests: an extrusion of a two-ring set creates two constructive bodies, each owning its
   ring and the typed height, in one revision and one undo entry; the set is consumed; a ring
   and a set behave the same in the ribbon's readiness; a set whose ring is too detailed for a
   mesh cap is refused with the ring's own sentence; the panel path is untouched. `cargo xtask
   ci` is green.
  `files: crates/engine/src/object_cmds.rs,crates/param/src/solid.rs,crates/model/src/contour.rs` — `8e5e5cb`

- `[x]` **X99** an armed boolean shows which ring is the base
  Why: The base ring of an armed boolean is the frame the result is born in, and nothing on
   screen says which ring that is: a plain click on the second ring replaces the selection, so
   the first loses its highlight while it is still an operand, and a Shift-click makes the
   last-picked ring the primary and the brightest. The maker sees two rings that look like one
   selection and cannot tell which one the subtraction cuts into.
  Shape: While a boolean is armed the base ring draws in an ink of its own — a second accent
   that means 'this is the frame' rather than 'this is selected' — and every operand keeps the
   ordinary selection ink. The scene frame carries the two inks per shape (the shell knows the
   arm and the base), the theme owns both colours and their contrast values (the icon role inks
   are the second owner, ADR 0090), and the status bar or the card names the base by its object
   name so the words and the picture agree. The base keeps its ink while the pointer hovers it,
   and the pair reads the same in the tree row.
  Done: Tests: an armed boolean draws the base ring in the base ink and its operands in the
   selection ink, and the ink is asserted headlessly on the frame's own shape list; dropping
   the mode returns every ring to the selection ink; the base ink has a measured contrast
   against the viewport's background in every theme; the base's name is on the card. `cargo
   xtask ci` is green.
  `files: crates/ui/src/theme.rs,crates/ui/src/editor/boolean.rs,app/src/document.rs,app/src/scene_build.rs` — `283bac5`

- `[x]` **X97** the contour edit's old shape and its working copy are almost one colour
  Why: The owner, in contour edit mode: the shape the edit started from and the working copy
   are almost one colour, so a change cannot be read at a glance. Measured: `BASE_COLOR` is
   `from_rgba_premultiplied(150, 150, 150, 160)`, which is a near-white grey (about 239 on 255)
   at 63 % — brighter than the draft it should sit behind — and `DRAFT_COLOR` is `from_rgb(120,
   200, 255)`, a bright blue. Two high-value inks whose hue differs and whose value does not,
   beside a grip ink of 240 grey and the renderer's own selection cyan `SELECTION_LINE_COLOR` =
   (0.15, 0.85, 1.0): four inks in the same family on one shape. On the light workspace both
   are pale over paper, which the `[gizmo]` entry in `plan/debt.md` already records for the
   whole screen-space overlay.
  Shape: Give the two roles a name and a value rule instead of two hand-picked numbers: the
   shape the edit started from is the quiet one — dim, thin, behind — and the working copy is
   the loud one, the action accent; both come from `crates/ui/src/theme.rs` so the light
   variant is a palette decision and not a second guess, which also pays the contour part of
   the `[gizmo]` debt entry and leaves the draft line and the size label in it. Colour alone
   should not carry the whole difference: a stroke weight and a dash are the second signal, and
   the pair must separate from each other, from the grip ink, from the renderer's selection
   cyan and from the plate's own material — a bright beech board and a dark one. Decide the two
   ends of the rule before the first line is drawn: the quietest a base may be and still read
   on paper, and the loudest a working copy may be and still let the material show through.
  Done: The two inks are two functions of `crates/ui/src/theme.rs` — no colour literal is left
   in `app/src/contour_gizmo.rs` for them — and a headless test over both palettes asserts
   their luminance separation from each other, from the grip ink and from
   `SELECTION_LINE_COLOR`; an offscreen render in the dark and the light theme over a light and
   a dark material shows the base reading as behind the working copy; `cargo xtask ui-rules` is
   green with the contour module no longer an exception, and `cargo xtask ci` is green.
  `files: app/src/contour_gizmo.rs,crates/ui/src/theme.rs,xtask/src/ui_rules.rs,app/src/ui_shots.rs,docs/decisions,plan/debt.md` — `01eff80`

- `[x]` **P21** a field label typed in another case lands as written, and the gate reads it as correct
  Why: Observation, from a session filing a task: `cargo xtask task set Y1 --field shape --body
   …` wrote ` shape: …` into plan/BACKLOG.md, with the label in the case it was typed, and
   `cargo xtask plan` answered `plan: ok` over it. The entry format writes `Shape:`, so the
   file now carries a label the format does not use, and only a reader notices. Expectation:
   the label is written in the spelling the format declares, or the write is refused; the gate
   does not accept a label in a case the entry format never writes. Suspected cause:
   `edit::set_field` (state-contract/src/edit.rs:204) hands the argument as typed to
   `field_lines`, while `known_label` (state-contract/src/edit.rs:219) and `parse::label_of`
   (state-contract/src/parse.rs:139) compare case-insensitively, so every check agrees with
   every spelling.
  `files: state-contract/src/edit.rs,state-contract/src/parse.rs` — `7da482a`

- `[x]` **X96** the along-contour move only travels one way, so a segment can be shortened and never lengthened
  Why: The owner, in contour edit mode with the card's *Along contour* switch on: a corner can
   only slide toward the far end of its segment, so a ring can be shortened but never
   lengthened — the drag stops at the opposite node and the typed length has one direction. The
   expectation is that an along move travels both ways: the corner passes its segment's end,
   the segment grows, and the neighbour that shares the corner follows. The clamp is measured:
   `ContourEdit::move_corner_with(Along)` calls `clamp_to_extent`, and `geom`'s
   `Line::clamp_to_extent` pins the parameter to `[margin/length, 1 - margin/length]` while the
   arc variant pins the sweep to the sweep it already has, so a corner can never leave its
   segment; `app/src/contour_gizmo.rs` treats reaching the far end as a collapse, which is what
   a shortening drag was built for.
  Shape: Separate the two rules the one clamp carries: the corner slides on the segment's
   supporting line or circle with no bound, the segment takes the new end, and the joint
   reconciles the neighbour it shares the corner with — a line keeps a non-zero length and an
   arc keeps a representable sweep, and a corner that would put either past what the document
   can hold is refused the way `join_corner` already refuses a mismatch. The collapse of a
   segment to nothing stays what a typed `0` and a drag to the far end mean. The typed number
   keeps the one meaning it already has — the distance from the fixed far end — so a smaller
   number shortens and a larger one lengthens the same corner, and its two ends are the
   segment's own: zero is the collapse, and the top is the arc's sweep plus
   `MAX_ARC_EXTENSION`, never a full turn, while a line's ceiling is the coordinate box the
   document stores. The card's switch stays the only control.
  Done: Tests: a model test moves a corner past its own end on a ring and on an open chain, on
   a line and on an arc, and the segment grows while the ring stays valid; the drag toward the
   far end still stops one margin short and a typed zero still records the collapse; a headless
   frame test drags a corner outward with the along switch on and the side grows frame after
   frame; the typed number is the distance from the fixed far end, so a smaller one shortens
   and a larger one lengthens the same corner, and a number past what the segment holds is a
   sentence naming both ends; `cargo xtask ci` is green.
  `files: crates/geom/src/segment.rs,crates/model/src/contour_edit.rs,crates/ui/src/contour_grips.rs,crates/ui/src/contour_edit.rs,app/src/contour_gizmo.rs,app/src/frame_tests.rs` — `93288fa`

- `[x]` **U122** the creation menu has artwork for every key it offers
  Why: The class and build menu the owner asks for is a list of six keys — Post, Shelf, Wall,
   Overlay wall, Evenly, By the area shape — and a menu row without a glyph is a placeholder
   among glyphs, the finding U84 and U117 both came from. crates/ui/src/icons.rs carries post,
   shelf, wall and void, the wavy contour panel and the cut shape panel (U117); a plain board,
   an overlay board, a row of boards and the largest rectangle inside a section have no drawing
   at all, and the plain Panel cell needs the plain isometric plate that panel.svg carried
   before U117 turned that file into the contour panel.
  Shape: Four masters under assets/icons/scene/. board.svg is the plain isometric plate on the
   canonical basis, drawn anew rather than copied back: face in the result tone, two passive
   thickness bands, the same plate the post and the shelf are. overlay.svg is the frontal board
   lying over the frame's face with one lap edge emphasised and the frame's edge passive behind
   it, so a lap reads as a lap and not as a second board. row.svg is three boards in a row with
   two equal gaps, both gaps the same width so the row says evenly. fit.svg is the shaped
   section in the passive tone with the largest rectangle inside it in the result tone. Each
   follows assets/README.md — the 24 grid, the one scene ink, fill-opacity in the two bands, no
   element outside the allowed list — and each gains its name in the scene row of the theme
   table and its constant in the icons! list.
  Done: The four files load and rasterise at 16, 22 and 26 px; the theme-table test and the uri
   count agree with the icons! list; every drawn icon holds the 2.25..21.75 footprint and the
   10..40 % coverage band; the glyphs read beside post, shelf, wall and void at 16 and 26 px;
   cargo xtask ci is green.
  `files: assets/icons/scene/,assets/README.md,crates/ui/src/icons.rs` — `eb01de7`

- `[x]` **U121** the work plane is the face under the first click, so a 3D sketch has a plane it can contain
  Why: The owner's decision in U119: a sketch in the 3D snap must draw on the plane of the face
   under its first click, and that is a task of its own. Today WorkPlane::from_camera freezes
   world XY (z = 0) for every view but an axis-aligned orthographic one, so a 3D sketch can
   capture only a candidate exactly on that plane; plan/debt.md records that the drawing tools
   hand the resolver no face at all (V5, U116).
  Shape: The draft asks the probe for the surface under the pointer while it is armed and, in
   the 3D mode, takes that face's plane as its plane; the first click freezes it, exactly as
   the camera plane is frozen today. The preview edge and the marker stand on the frozen plane,
   the plane is drawn as a faint guide while the draft is open, and a click on empty space
   keeps the camera plane. The face is the one the ruler already measures (it steps past a
   product's reserved box). The 2.5D mode keeps today's reading: the plane is where it is, and
   a candidate above it answers with its foot.
  Done: Tests: a sketch started on a board's top face stores its points in that face's plane;
   its own corners capture in 3D; a sketch started on empty space keeps the camera's plane; the
   frozen plane does not follow the camera mid-draft; one offscreen shot of the guide and the
   marker on the face plane; cargo xtask ci is green.
  `files: app/src/draw_gizmo.rs,app/src/gizmo_math.rs,crates/model/src/project/snap.rs` — `b0c2980`

- `[x]` **P19** the plan still sends a session to take the rename that already landed
  Why: R1 closed at `d4a56f3`: the name has one home (`theme::PRODUCT_NAME`), the format is
   `furniture.scene` and the crates are bare. But `plan/rename.md` still opens with "R1 waits
   for the release … Take it back with `cargo xtask task take R1`", the `[release]` entry in
   `plan/debt.md` still says to run the four commits first, and `AGENTS.md` §1 and §9 still
   send a reader to the file. A session that believes either does work already in the tree, and
   the plan gate cannot see it because every path still exists.
  Shape: Decide what the file is now — history, which `git log` already keeps, or a record of
   what the four commits measured — and with the first choice delete it and every reference to
   it: `AGENTS.md` §1 and §9, the `[release]` entry in `plan/debt.md`, the row in `plan/map.md`
   if there is one, and the skills that name it, which `cargo xtask skills` checks as
   backticked paths.
  Done: No plan file, `AGENTS.md` entry or skill tells a reader to take R1 or to run its four
  commits — `plan/rename.md` opens as the record of the rename that landed at `d4a56f3`
  and names them, the `[release]` entry has left `plan/debt.md` with its tag, and
  `cargo xtask plan`, `cargo xtask skills`, `cargo xtask docs` and `cargo xtask ci` are green.
  `files: plan/rename.md,plan/debt.md,AGENTS.md` — `c4cbca5`

- `[x]` **P26** a stream checkout writes only its own two plan files
  Why: A stream worktree writes plan/BACKLOG.md, plan/map.md and the rest of the shared plan
   files today, so every stream merge meets the same files on both sides: BACKLOG was touched
   by both sides in twelve of the last twenty-five merges, docs/decisions/README in nine,
   plan/map.md in six. AGENTS.md §6.2 says plan/ has one writer, the primary checkout on dev;
   the tool does not enforce it.
  Shape: The task and state and file verbs refuse a write to a shared plan file when the
   checkout is a declared stream worktree, and keep task step and task note for the stream's
   own two files (plan/SESSION.<key>.md and plan/notes/<ID>.md), refusing a step or a note for
   another stream's task. The branch comes from Git::branch and the declaration from the
   STREAMS: line; the refusal names the stream, the two files it does own and the primary rule.
  Done: A write of a shared plan file from a stream/ checkout is refused with a sentence naming
   the stream and its own two files; step and note still work there for its own task and are
   refused for another stream's; the primary checkout is unchanged; tests cover all of it and
   the plan gate stays green.
  `files: state-contract/src/cli/write.rs,AGENTS.md` — `0fd84bf`

- `[x]` **P18** two decisions carry the number 0104, and the index cannot see it
  Why: `docs/decisions/` holds `0104-a-ghost-of-a-missing-node-is-shell-paint.md` and
   `0104-supply-names-four-sources.md`, and `docs/decisions/README.md` lists both rows under
   one number, so "ADR 0104" in `app/src/box_gizmo.rs`, `crates/model/src/class.rs`,
   `plan/questions.md`, `PROJECT.md` and four notes names two different decisions. `cargo xtask
   docs` cannot see it: `state-contract/src/cli/docs.rs` compares numbers only and dedups the
   index list, so two files that share one number both match and the row count still agrees.
  Shape: Renumber the supply record to the next free number across its file name, its index row
   and every reference that means it (the supply one: `crates/model/src/class.rs`,
   `plan/notes/T1.md`, `plan/questions.md`, `PROJECT.md`), and make the check reject two files
   with one number and one number listed twice — a scratch directory and a test per case, the
   way the index check tests its own mismatches today.
  Done: `cargo xtask docs` fails on a scratch directory holding two files numbered 0180 and on
   an index that lists 0180 twice; the tree has one record per number and every "ADR 0104"
   reference names one of them; `cargo xtask ci` is green.
  `files: docs/decisions/README.md,state-contract/src/cli/docs.rs` — `487bb25`

- `[x]` **Y3** the render reads the catalogue, not a shader graph: decor with grain, banding and hardware
  Why: Our material is a catalogue record — kind, nominal thickness, decor, grain availability
  (`PROJECT.md`, ADR 0148) — and a final image has to show the board a workshop buys: the
  decor at its real texel scale, the grain along the direction the piece is cut, the banding
  in the colour of its own band, the handle as metal. A shader-node material format would put
  a foreign vocabulary into the document and be a bigger model than the furniture needs (§4.6,
  §4.9). Grain direction is one of the open model questions in `PROJECT.md`: the render reads
  whatever the document stores when that question is answered, and this task does not decide
  the storage.
  Shape: The frame's ability, and not the mapping: a decor value on a drawable — the picture,
   the millimetres one image width covers and the quarter turns its grain runs by — which the
   surface's colour multiplies; the viewport samples it through one texture per decor, and the
   tracer carries the same value as its own table and filters it with its own bilinear, repeat
   and sRGB-to-linear arithmetic. Grain is the renderer's vocabulary: the document's storage
   question stays open in PROJECT.md. Exposure and the filmic tone map are the command's
   settings and were already there; the viewport keeps its own colours. The mapping from a
   record, its banding and a handle's finish is Y7's.
  Done: Tests: a panel with a striped decor shows the stripes along the item's grain direction
   and a rotated item turns them, in the viewport and in the tracer's picture; an item that
   names no decor renders a flat colour rather than black; the exposure field darkens the image
   monotonically; cargo xtask ci is green.
  `files: crates/scene/src,crates/render/src,crates/final/src` — `a510037`

- `[x]` **J20** the agent is taught the domain and the tool families before it builds
  Why: Measured 2026-11-21: a caller sees five tools and a command_list of 64 ids with labels
     and schemas, and nothing says which world a request belongs to. A nut, a carcass and a scene
     light look alike to a model, the guide a person carries is only in docs/, and the wardrobe
     built by hand in app/tests/recipes came out in millimetres where the document wanted
     micrometres (X115). ADR 0192 answered with Rust recipes (carcass.box, wardrobe.hinged),
     which the owner rejected on 2026-11-21: a construction must not be hardcoded; the model
     composes commands and the program teaches it the domain. Nothing in the tree states how a
     build starts (a product frame), which shapes the frame takes (Footprint: rectangle, cut
     corners, a drawn ring), which roles the parts play (model::class::registry(), 78 rows with
     aliases like «стойка») or that a rod has a class row (20.06) and no creation command.
  Shape: One guide the model reads before its first command: engine::guide() returns one JSON
   value — the two worlds (furniture: the product frame and the parts inside it; geometry: free
   bodies), the order of a build from scratch, the frame shapes with a worked radius-corner
   example, the three stances of ADR 0105 with their rotations, the class registry's roles with
   their aliases, the units and the four sides — built from the registries so a name cannot
   drift, plus one family word per command (furniture, geometry, tree, scene). It travels in
   command_list and as z3l guide.
  Done: Every registered command carries exactly one family and the guide names only ids the
   registry holds; the guide lists every assignable class row once with code, label and
   aliases; a test turns a panel by each stance and holds it to ADR 0105; the guide's
   radius-corner envelope parses into a Footprint::Cut with a fillet; command_list and z3l
   guide print the same value; cargo xtask ci is green.
  `files: crates/engine/src,crates/mcp/src/server.rs,app/src/cli.rs` — `1dcd495`

- `[x]` **J18** a batch step cannot name the id an earlier step creates, so one build is several batches and several undo entries
  Why: Measured 2026-11-21 while building the wardrobe in the window: a batch step cannot name
   the id another step creates, and the id is only known after the step runs, so banding a
   panel needs a second batch and the build becomes three undo entries instead of one - 14
   creates, 19 bands, 5 bodies. `command_batch` promises one undo entry per call and
   `BatchStep` carries a command id and a plain params object, so there is no way to write
   `panel: <the panel line 3 made>`; the CLI recipe has the same hole and the wardrobe fixture
   gets round it by hard-coding the ids of a fixed scene, which breaks the moment the document
   already holds anything.
  Shape: One way for a later step to name what an earlier step made: a name a step gives its
   created node and a reference a later step resolves against it, resolved as the batch runs,
   so one build is one call and one undo entry. The reference is a batch concept, not a
   document one: nothing new is serialized and a saved scene has no placeholders.
  Done: A test builds a panel and bands it in one batch and asserts one undo entry and one
   landed document; a test asserts a reference to a step that refused or made nothing is a
   readable refusal naming the step; a saved scene after a batch holds no reference, only ids.
  `files: crates/engine/src/batch.rs,crates/engine/src/session.rs,crates/mcp/src/server.rs,crates/mcp/src/tools.rs,crates/mcp/src/report.rs,app/src/cli/recipe.rs,app/tests/recipes/wardrobe-800x460x2200.jsonl,docs/decisions/README.md` — `831a9ef`

- `[x]` **Y2** the tracer converges: three lobes, next-event estimation and a sampler that is not white noise
  Why: A diffuse-only tracer with uniform sampling needs four to eight times the samples for
   the same noise, and that gap decides whether a workshop waits a minute or ten. The reference
   project carries the three pieces that close it — next-event estimation with multiple
   importance sampling, an Owen-scrambled Sobol sampler whose own measurements put it 25 to 40%
   ahead of white noise, and Russian roulette — and its shader is 2.5k lines of published
   technique rather than research.
  Shape: BSDF evaluation and sampling for diffuse, GGX metal and rough dielectric, the last
   with the energy-compensation tables a rough conductor needs so it does not darken as
   roughness rises. The dielectric is refractive: an index of refraction, total internal
   reflection and a Beer-Lambert absorption per world unit, so a pane or a sphere of tinted
   glass behaves like glass and not like a shiny film. Glass concentrates light, so the
   estimator carries one documented clamp on the radiance a single sample may bring, and the
   bias it costs is measured rather than chosen by feel. Lights sampled by emitted power
   through an alias table, MIS weights between the light sample and the BSDF sample,
   Owen-scrambled Sobol in 2D pairs, and Russian roulette past a fixed depth. The sampler and
   the BSDF maths live in pure Rust beside the shader and are unit-tested, and the shader is
   their transcription, so a wrong weight fails a test without a GPU.
  Done: Tests: the white-furnace case renders a diffuse sphere under a uniform environment to
   that environment's radiance within 1%; a 4096 spp reference and a 200 spp render of the
   fixture agree within 2% linear RMSE; a pane of tinted glass over a patterned floor shifts
   the pattern by the thin-lens direction the index of refraction predicts and darkens it by
   the absorption the thickness and the tint name; the first 8192 sampler points are unique and
   the distribution test passes; the metal's directional albedo at roughness 1 is within 1% of
   its table; the clamp's bias is measured against an unclamped reference and written into the
   note; `cargo xtask ci` is green.
  `files: crates/render/src,crates/geom/src/lib.rs` — `7491499`

- `[x]` **J17** a product cannot be opened over the channel, so no furniture part can be born
  Why: Measured 2026-11-21: `product.create` succeeded (node 3, and `query box` reports 800 x
   460 x 2200 at the origin) and `command_list` then answered `open_product: null`; `query
   niche` at [400, 230, 1000] answered `no niche at ... the point is outside every product` and
   `panel.create` stays `enabled: false`, because a part is born only inside the open product
   (ADR 0098). Opening is a session view operation (`Session::open_product`,
   `crates/engine/src/session.rs:159`), not a command: the headless CLI opens with `--product`
   (`app/src/cli/recipe.rs:99`) and the window opens what a person double-clicks, so a caller
   over the channel has no door at all and every furniture command is unreachable after the
   frame is made. The CLI is no better for a recipe that makes its own frame: it opens the
   product before it runs the batch, so `z3l run` on an empty scene answers `panel.create
   cannot create furniture here: Create a product first` at line 2 of a recipe whose line 1
   makes the product - which is why the wardrobe recipe in `app/tests/recipes` starts from a
   scene that already holds the frame.
  Shape: One way for a caller that is not the window to say which product it works in: a view
   operation on the same tool surface (a field the batch carries, or a question about the
   session) that writes no document field, moves no revision and leaves no undo entry, exactly
   as the session method does, with ADR 0098 keeping one product open. The answer of a batch
   then names the product it ran in.
  Done: A test binds a session with no open product, opens one over the channel and asserts a
   panel lands inside it; a test asserts a scene with two products and none named answers the
   sentence the CLI already uses; a test asserts opening writes no revision and no undo entry.
  `files: crates/mcp/src/server.rs,crates/engine/src/session.rs,app/src/cli/recipe.rs` — `a838503`

- `[x]` **Y1** the final render is our own tracer, and it draws the view the viewport shows
  Why: The owner needs a final render, not a screenshot: one still image at print resolution,
   from the camera the viewport already shows. The reference project was measured before the
   road was chosen (`plan/notes/Y1.md`): 18.6k lines, of which about 40% is what a furniture
   scene needs — the integrator, the sampler and the denoiser — while the part it is clever at,
   CWBVH compression and mesh streaming, is for scenes of millions of primitives and a whole
   kitchen is tens of thousands. Taking it as a dependency is permitted by its Apache-2.0
   licence and still wrong: it would add a third `wgpu` pin beside `render` and `egui-wgpu`,
   which must bump together (§5), and it would hand the quality tuning to a project with one
   maintainer. The reason for our own is ownership, not the licence.
  Shape: New crate `crates/final` at L5, registered in the layer map of `xtask/src/main.rs` and
   in `PROJECT.md`, the single crate that owns this pipeline and the only place the
   final-render code lives; it borrows the `wgpu` device the shell already made instead of
   opening one. Input: the frame's triangles from `mesh` at the current revision, the
   document's light objects in watts with inverse-square falloff (ADR 0039), the session
   camera. A binned-SAH BVH2 built in Rust over that triangle soup and flattened for traversal;
   a compute pass that traces one primary ray per sample and estimates light from the
   document's quads and points, diffuse only, uniform sampling, a fixed sample count; PNG out
   through the `image` crate. One command `render.final` carries progress and cancel. Every
   technique is implemented from its published source, named in the note and in the ADR: the
   reference project is measured and read for its approach, never copied as text, so no file,
   comment, test or golden image of it enters the tree and `ATTRIBUTION.md` gains nothing
   (§4.6). The ADR records the decision and its deliberate limits: no spectral renderer, no
   volumes, no hair, no displacement, no requirement for hardware ray tracing.
  Done: Tests: `render.final` writes a PNG of the fixture scene, and the image's camera matches
   the viewport's to within a pixel at a known point; a second run on an unchanged revision
   reuses the BVH and a changed revision rebuilds it (a counter, not a wall clock); cancel
   returns to the idle session and leaves no file; the BVH and the ray maths have unit tests
   without a GPU; the ADR is filed and listed; `cargo xtask layers` accepts the new crate and
   `cargo xtask ci` is green.
  `files: crates/final/src/lib.rs,crates/final/src/gpu/shader.wgsl,app/src/render_place.rs,app/src/cli/render.rs,crates/ui/src/render_page.rs,app/src/header.rs,docs/decisions/0210-the-final-render-is-our-own-tracer-and-a-job.md,docs/decisions/0211-the-render-is-a-place-beside-the-file-menu.md` — `9601198`

- `[x]` **J7** the window has a chat, and a scripted backend runs a turn without a network
  Why: This is the goal in the owner's words: a person talks to the agent in the application's
   own window. ADR 0186 puts the panel in the shell and the port in `mcp`, ADR 0189 the
   endpoint and the key, ADR 0190 the two modes, ADR 0187 the turn — and none of it exists.
  Shape: `app/src/chat/` draws the conversation, the mode switch and the refusals;
   `ChatBackend` in `mcp` gets a scripted backend first, so a whole turn runs in a test without
   a network, and the OpenAI-compatible one second. One edit scope per message, a consent
   screen before the first request, and the key from `Z3L_AGENT_KEY` or the owner-only file,
   never from `settings.json`.
  Done: A frame test drives a turn from a scripted backend and asserts one undo entry, the
   panel drawing a mutation refused in `plan`, and a cancelled turn leaving no partial write;
   the surface has its `HOST_OWNERS` row and its inventory entries; `cargo xtask ui-rules` is
   green.
  `files: app/src/main.rs,app/src/chat.rs,crates/mcp/src/chat.rs,crates/engine/src/session.rs,crates/text/src/messages.rs,crates/ui/src/inventory.rs,xtask/src/ui_rules.rs` — `cb37ec6`

- `[x]` **X102** X99 a primitive is an operand of a body boolean
  Why: A primitive is a solid a maker can see and pick, and it is what a workshop reaches for
   when a hole is round: the owner selected a sphere, pressed Subtract, and the three cells
   were dead. They are dead because a boolean operand is a Constructive — a ring swept on Z —
   and the plan compiler has one way to build a base: sweep a profile. A sphere is a revolve, a
   cone is two radii and neither is an extrusion, so a primitive cannot be compiled into a
   SolidPlan at all.
  Shape: Two roads, and the first is the one to take unless the measurement says otherwise: (a)
   give the kernel port a way to build a body from the closed triangle mesh the primitive
   evaluator already produces (mesh::build_primitive_mesh), so param's resolver hands the
   backend a mesh body for a primitive operand and every primitive becomes an operand of every
   boolean; or (b) widen SolidPlan with a revolve and a frustum primitive, which is more kernel
   work and still leaves a mesh cutter unusable. Either way the armed mode reads which body
   kinds it accepts from what the compiler can build, so the cells are never dead without a
   sentence.
  Done: Tests: a sphere subtracted from a block leaves the block with a spherical void of the
   expected volume; a cylinder primitive cuts a round hole in a slab whose face it starts on;
   the three Model cells arm on a selection of two primitives and on a primitive beside a
   constructed body; a primitive target that is cut refuses with a sentence rather than a dead
   cell while its road is unbuilt
  `files: crates/param/src/constructive.rs,crates/model/src/object.rs,crates/model/src/primitive.rs,crates/kernel/src/lib.rs,crates/kernel-truck/src/lib.rs,crates/ui/src/editor/boolean.rs` — `ae7d115`

- `[x]` **J6** the local channel attaches an agent to the window a person is looking at
  Why: ADR 0188 allows a local control channel with a per-run token, and the reason is
   measured: a stdio child edits a saved file, not the document a person is looking at, so
   without the channel the agent cannot work in the window the product is about.
  Shape: `--attach` binds `127.0.0.1` on an ephemeral port, mints 256 bits from the OS CSPRNG,
   writes the port and the token into an owner-only file in the settings directory and removes
   it on exit; the setting is on by default and switches it off; the tools are the headless set
   plus `ui_inspect`; a request without the token is refused before it is read as a command,
   and a turn still dispatches at a frame boundary.
  Done: A test with the token reaches `command_list` and one without is refused; the token file
   is owner-only and gone after a clean exit; a second instance's file does not take the first
   one's channel; an unauthenticated request never reaches the dispatcher.
  `files: app/src/main.rs,crates/engine/src/session.rs,app/src/settings_store.rs` — `66e6f83`

- `[x]` **P23** a stream worktree cannot read its own state: the base-lag rule belongs to the primary checkout
  Why: Why: A stream worktree cannot read its own state. `cargo xtask status` in z3l-wt/agent
   answers "`STATE: base=72b7164` is not the tree this plan describes: `AGENTS.md` changed
   since, and `state=idle` means the plan is written" and prints nothing at all; the render
   worktree answers the same about `base=229b539` after its first code commit. The rule is
   right where it was written — in the primary checkout, `base` describes the tree that
   checkout has — and it cannot be judged from a stream checkout, where the commits after
   `base` are that stream's own work and the plan is deliberately not written there (§6.2: a
   stream commits code and never `plan/`). `stream/catalog` and `stream/prototypes` pass today
   only because their plan copies happen to carry a `base` the rule likes. The cost is exact:
   `status` prints no clock, no streams and no entry, so a session that opens a stream worktree
   starts by reading files by hand, and a stream's own `task step` is refused because the gate
   it runs sees that one violation and the write removes nothing.
  Shape: Shape: The tool reads the checkout it runs in — `git rev-parse --abbrev-ref HEAD`
   through the `Git` port — and when that branch is `stream/<key>` for a stream the plan
   declares, the base-lag rule is not applied: it speaks about the primary checkout's tree, and
   the primary is where it is judged. The skip is said out loud in the `status` and `plan`
   blocks ("the base-lag rule is the primary checkout's; this is `stream/render`"), because a
   silently skipped check is a check nobody trusts. The ancestor check stays everywhere: a
   `base` that is not a commit or not an ancestor of `HEAD` is wrong in any worktree.
  Done: Done: A test builds a repository whose branch is `stream/render` with a declared
   `render=Y,L` and one code commit after `base`: `cargo xtask plan` passes there, while the
   same tree on `dev` still fails the lag rule; the `status` block carries the sentence that
   says which checkout the rule belongs to; a stream branch whose stream the plan does not
   declare keeps the old refusal.
  `files: state-contract/src/validate.rs,state-contract/src/git.rs,state-contract/src/cli/read.rs` — `6c7f854`

- `[x]` **N30** a cutout that splits the panel is refused by the command, not by the drawing
  Why: A through cutout that crosses the whole core splits the board in two, and nothing writes
   that is a panel: `PanelPlan::fold` answers `CoreNotOneRegion` only when the body is
   evaluated, so the command stores the cutout, the revision moves, undo gains an entry and the
   panel simply stops drawing. The maker reads a vanished board instead of a refusal, and the
   ghost that previewed the cutout said nothing either.
  Shape: The rule is the one `panel.outline.set` already keeps: a command validates what it
   would produce before the document changes. `panel.machining.add` and
   `panel.machining.update` run the same 2D subtraction on a copy of the panel's core region —
   `PanelGeometry::core_region` minus the new cutout — and refuse when it leaves more than one
   piece, with a sentence that names the panel and the split; a blind cutout never reaches the
   core's full thickness and keeps its own rule. The preview ghost of a fill and the cutout
   card's add button both read the same check, so the refusal appears where the cutout is
   chosen.
  Done: Tests: a cutout that crosses the whole board is refused by `panel.machining.add` and
   `panel.machining.update` with the panel and the split named, and the revision, the undo
   stack and the panel's records are unchanged; the same cutout on a panel with a material that
   reaches only part of the width is accepted; a cutout that removes the core entirely is
   refused by the same sentence; the golden panel keeps its blind cutout. `cargo xtask ci` is
   green.
  `files: crates/engine/src/panel_cmds/machining.rs,crates/param/src/machining.rs,crates/model/src/panel/geometry.rs` — `5d054a2`

- `[x]` **J5** a client we did not write drives the editor, headless
  Why: ADR 0185 puts the tools over stdio and ADR 0186 puts the transport in a crate of its
   own; none of it exists — no `mcp` crate, no `rmcp`, no `tokio`, and nothing outside the
   process can call a command except the command line. A client we did not write cannot reach
   the editor at all.
  Shape: `crates/mcp` at layer 7 with the projection of `CommandRegistry::specs()` into the
   four coarse tools, the row in the layer table that forbids `egui`, `wgpu` and `eframe` in
   it, and `z3l mcp serve [<scene>]` as the subcommand that speaks stdio and binds nothing. The
   crate, the layer table, `PROJECT.md` and `AGENTS.md` §3 change in one commit, as ADR 0028
   and ADR 0186 require. `command_list` says of each command whether it is enabled in this
   session and, when it is not, the sentence that names the condition, so `CommandSpec` grows a
   reason beside its predicate: the clause J2 measured and left to the first door that needs
   both halves.
  Done: A test drives a served session over stdio through `command_list` and a two-line
   `command_batch`, and asserts one undo entry and one write; `command_list` carries the
   sentence that says why a disabled command is disabled, in the command's own words; `cargo
   xtask layers` accepts the crate and rejects `egui` in it; `z3l mcp serve` on a scene writes
   the file the way `z3l run` does.
  `files: xtask/src/main.rs,PROJECT.md,Cargo.toml,app/src/cli.rs,crates/engine/src/commands.rs` — `5403358`

- `[x]` **G4** an area between contours is picked and extruded, the SketchUp way
  Why: A drawing made of several contours encloses areas between them and inside their holes,
   and nothing reads an area: a push/pull pointed at the space between two rings sees only the
   rings, so a maker who drew a frame cannot extrude the opening it leaves.
  Shape: The regions a contour set already encloses are derived, not stored: the arrangement of
   `geom::Region` booleans gives the faces of a planar subdivision, and the area under the
   pointer is the one whose sampled polygon contains the ray hit, exactly as the empty-space
   tool measures its cell. The hover highlights that region through the session overlay (ADR
   0093), the click arms a pull, and the pull extrudes the chosen area as its own body with the
   contour set untouched; the vocabulary of a picked face reuses the one `selection` already
   has, so an area is a query result and not a document field.
  Done: Tests: hovering the gap between two nested rings highlights exactly that ring; hovering
   inside a hole of a set highlights the hole; a click pulls the highlighted area into a body
   whose profile is that area; a set of one ring behaves as it does today; the overlay moves no
   revision. The area is derived on read and cached by the set, its revision and its placement.
  `files: crates/geom/src/boolean.rs,crates/mesh/src/lib.rs,crates/model/src/object.rs,crates/ui/src/draw.rs,crates/param/src/solid.rs` — `229b539`

- `[x]` **P20** the tool files a task where work is collected, and an interjection still takes the order
  Why: `task add` filed every entry at the end of `## Now`, so a session that collected twelve
   tasks had to `defer` twelve of them one by one, and a filing session moved the order under a
   worktree that was working through it. The plan has one writer precisely so that one session
   cannot disturb another's order, and a verb that starts by doing exactly that fights the rule
   it serves.
  Shape: A new entry lands at the end of `## Next`, the section work is collected in before a
   stream takes it; `--section Bugs` still files a defect and `--at top` still means the
   owner-directed interjection, which now implies `## Now` because a task at the top of `##
   Next` is not an interjection. The tool's own warnings, `AGENTS.md` §6.1 and
   `state-contract/README.md` say the same thing.
  Done: A test asserts a new task joins `## Next` and leaves `STATE: task=` alone, and another
   asserts a section named beside `--at end` receives the task; the interjection test passes
   with no `--section`; `cargo xtask ci` is green.
  `files: state-contract/src/cli/write.rs,AGENTS.md,state-contract/README.md` — `02b2dc4`

- `[x]` **U120** a round body answers its own places, not the corners of its box
  Why: The owner: snaps must work on bodies of revolution — a sphere, a cylinder, a cone and
   the ones that come later. Today Scene::object files a bound box for every geometry and a
   single centre for a primitive: a cylinder (a drawn circle swept on Z) therefore offers the
   eight corners of the square around its base, which are points in the air, and its upper rim
   and axis nowhere; a cone answers its box and its middle, not its apex or its base circle; a
   sphere answers the box face centres — six points on the surface, but chosen by the world
   axes rather than by the body. A marker on the corner of a box around a round body names a
   place no maker can work at, in either snap mode.
  Shape: A geometry answers its own places: the bounding box leaves the snap scene and each
   payload files what its parameters describe. A sphere files its centre, its two poles and the
   equator quadrants of its own frame; a cone files the base centre and rim, the top rim when
   it is truncated, the apex and the axis; a swept round body files the drawn ring and the same
   ring lifted by the extrusion height plus the two axis ends; a mesh keeps its bound box and
   nothing else. The match over PrimitiveKind is exhaustive, so a new primitive is a compile
   error until it answers its places, and each round answer ships with a test that the point is
   on the surface (a sphere: the radius of every mark, a cone: inside its radii and height)
   rather than in the air around it.
  Done: Tests: a snap on a cylinder lands on a rim circle and on its axis ends and never on a
   box corner; a cone answers its apex and its base circle; a sphere's marks all lie at its
   radius; the pointer over the empty air beside a round body captures nothing of it; a future
   PrimitiveKind cannot be added without its arm.
  `files: crates/model/src/project/snap.rs,crates/model/src/primitive.rs,crates/model/src/tree.rs,app/src/frame_tests.rs` — `b56d0bc`

- `[x]` **N36** a part never runs through a post the pointer never pointed at
  Why: Why: The owner, on the same cabinet at `/home/alx/skaf.z3l`: «уже очень хорошо, но
  посмотри сцену ещё раз. В одном случаи полка прошила стенку». Measured on the file: the post
  «Стойка» (id 12) stands at x 1792..1817, y 1090..3704, z 2457..3885, and the shelf «Горизонт
  5» (id 14, z 3212..3237) is the frame's own ring, so it runs through the post over its whole
  2244 mm width. The post was there before that shelf was planned (id 13, «Горизонт 4», is
  clipped at x = 1792 exactly). The cause is the probe: every ray is cast from the pointer, so
  a wall the pointer's own rays never meet is invisible to the cell — a point standing past
  the post's far end, in the top-left arm, looks along +x above the post and sees nothing. ADR
  0204 made the shape the frame's whole ring, which is what turned that blind spot into a part
  through a wall: the piece-only cell of ADR 0203 could not reach the post either, but it also
  never claimed to.
  Shape: Shape: A body standing in the space the frame reserves bounds the part, whether or not
  a ray from the pointer ever met it. After the probe rounds settle, every surface of the
  surroundings is read in the product's frame: a body whose box does not reach into the cell's
  own height is no wall of the plan (a shelf below, a board above); a body that stands in the
  ring and spans the cell from floor to ceiling is a post, a divider or a side wall, and the
  ring is clipped at the face the pointer stands behind — the rule a hidden body already trims
  by (X73, ADR 0175) — chosen by `trimmed_ring`: of the body's four faces, the side the
  pointer stands on wins, and a hand inside the body's own footprint takes the cut that keeps
  the most of the frame. A body that stands inside the cell without spanning its height is
  refused as before, because the void is then no one cell. The rounds repeat until a round
  clips nothing, so a post behind a post is bounded too, and the loop is bounded by the cell's
  own round budget.
  Done: Done: `a_part_never_runs_through_a_post_the_pointer_never_pointed_at` — a notched frame
  with a post in the arm beside the pointer's own: the niche is clipped at the post's face and
  no point of the Shape plan's outline stands inside the post. On `/home/alx/skaf.z3l`, a
  scratch probe (deleted): the niche at three heights around the post is 1792 mm wide, the
  Shape plan runs x 0..1792 and crosses the post nowhere, nothing outside the frame; a sweep
  of 1771 plans over eight heights found no planned part overlapping any existing panel's box.
  `the_part_a_shaped_case_creates_stands_inside_its_footprint` now gives each part a fresh
  case, because a part left standing is material and the next one is measured against it.
  `files: crates/model/src/project/niche.rs` — `72b7164`

- `[x]` **N35** a niche keeps the whole shape the frame draws
  Why: Why: The owner, on the saved scene /home/alx/skaf.z3l and the screenshot `Screenshot
  from 2026-11-21 14-43-28.png`: «Простая панель не все места определяет. Со стороны радиуса
  вообще не определяется ниша. Фигурная панель не заливает всю форму каркаса. При частичной
  заливки вместо радиуса скос. Я ожидаю, что фигурная панель сможет заливать всю форму ниши с
  неважно каким каркасом.» Measured on that file, whose product reserves an L 2244 x 4423 x
  3885 with a 1746 mm arc on its long side: (a) `ui::pointer_face` entered the product's
  **box**, so a ray over the corner the arc cut away named a point outside the ring and
  `Project::niche` answered `Outside` — «со стороны радиуса не определяется ниша»; (b) the
  cell was seeded from the **convex piece around the pointer** (N34, ADR 0203), so the Shape
  mode filled one arm of the L and never the frame — 1654 x 2688 in the left arm; (c) a fit
  searched that piece, so the rectangle was 1654 x 2688 where the frame holds 2087 x 2703 and
  in a bulge it stood away from the pointer; (d) any fill with a hidden body or a post fell
  back to the chord polygon and the arc became a chamfer. The owner's expectation is stated:
  the shape mode takes the whole form of the frame, whatever the frame is.
  Shape: Shape: The niche keeps **two readings of one frame** (ADR 0204). The **ring** is the
  space the frame reserves, whole and of any form: `frame_ring` stops at turning a drawn ring
  counter-clockwise, and the pointer only has to be inside it, so every point of an L answers
  the same cell, its box is the L's own bounds, and the section — the ring clipped by the
  walls the probes met, around the pointer — is what a `Shape` part takes, arcs and all. The
  **piece** is the convex cell around the pointer that N34 read, and it keeps its job: the
  planes, the corners, the probes and every stance that is not a shelf's are cut from it
  because they are plane algorithms. `ui::pointer_face` enters the **reserved prism** — the
  ray's spans inside the footprint ring intersected with the floor-to-ceiling band, from
  `Region::line_intervals` — instead of the envelope's box, so the cursor finds the space
  behind a corner the frame never gave away. A fit searches the whole section
  (`Niche::section_polygon`) and is the largest rectangle **through the pointer**
  (`search_rectangle` with a point), because the largest rectangle of an L stands in the arm
  the hand may be nowhere near; every candidate is validated against the whole outline
  (`band_span` over the outline's breakpoints, `rect_inside` by a Liang-Barsky crossing test),
  so a band the outline narrows can never pass.
  Done: Done: `ui::pointer_face` names the point where the ray enters the ring extruded from
  floor to ceiling, and a test proves a ray over a notch's corner finds the arm behind it
  while the box's own entry answers `Outside`. On `/home/alx/skaf.z3l` every point of the L
  answers a niche whose box is 2244 x 4423 and whose `Shape` plan is the whole six-segment
  ring with its arc, `Fit` and `Shape` both with no outline point outside the frame.
  `a_notched_frame_reserves_the_whole_shape_it_draws` and
  `a_point_in_a_bowed_frames_bulge_is_inside_the_void` pin the ring's whole shape and its box;
  `the_pointer_enters_the_space_the_frame_reserves_and_not_the_box_around_it` pins the entry.
  A saved panel created before this change keeps the chord it was made with: re-creating it in
  the Shape mode gives the arc (N33).
  `files: crates/model/src/project/niche.rs,crates/model/src/project/fill.rs,crates/ui/src/void.rs` — `223e2b1`

- `[x]` **N34** a frame drawn as a contour builds a part, in the convex piece around the pointer
  Why: The owner, on the saved scene /home/alx/skaf.z3l whose frame is drawn from a contour:
   «ни одна панель не строится. Во всех видах каркаса должна строиться панель». The ring there
   is an L — one right turn at (1684, 3703) µm, a 1746 mm arc for its bottom — and
   `Project::niche` answers `NicheRefusal::Footprint` for every point inside it, measured on
   the file, so no fill builds in any mode or class. The refusal is N29's rule (ADR 0201): a
   ring that is not one convex ring reserves no one cell, because a cell is planes only. The
   owner answers that a frame of any shape must build a part.
  Shape: The ring is no longer refused. Around the pointer the frame's ring is clipped by every
   edge's half-plane whose free side holds the point, through a new
   `Region::clip_half_plane_around` (the exact boolean, so arcs stay arcs), and the cell is the
   **convex piece of the frame around the pointer**: an L gives its bar for a point in the bar,
   its column for a point in the column, and the square both arms share for a point in the
   corner. The plane seed, the exact section, both fill modes and the ghost then read that
   piece, so every existing rule follows it. A point the ring does not hold is `Outside` as it
   already was, and a ring still not convex after the clip — an arc bulging into its own shape
   — keeps `Footprint` with its sentence.
  Done: Tests: an L-shaped ring gives a cell whose section is the arm the pointer names, a Fit
   rectangle and a Shape contour inside the frame, and a panel the command creates; a point in
   the notch is `Outside`; a ring with an inward arc is still a readable refusal; the box and
   the convex-ring cases keep today's answers; `cargo xtask ci` is green.
  `files: crates/geom/src/ring.rs,crates/model/src/project/niche.rs,crates/model/src/project/fill.rs` — `8fc6dd7`

- `[x]` **N33** a niche keeps the frame's radii instead of cutting them to chords
  Why: The owner, on the saved scene /home/alx/skaf.z3l: «Полка, которая должна принять форму
   ниши, не видит радиусы каркаса». The product there reserves 600 x 560 x 720 with a 200 mm
   radius on its top-left corner, and the shelf the empty-space tool creates in the Shape mode
   is a rectangle with a 200/200 chamfer on that corner. Measured on that file:
   `Project::niche` answers the section as the pentagon (0,0), (600,0), (600,560), (200,560),
   (0,360) at every height, so `classify_outline` reads a chamfer. The chord is
   `seed_polygon`'s doing (N29, ADR 0201), which took a curved edge by its chord because the
   cell is planes only; N29's own Shape promised a rounded corner would come out as the case's
   own outline, and `classify_outline` already draws radii, so this is the deviation N29's debt
   entry filed.
  Shape: The niche keeps the frame's arc. `Cell` holds the exact base ring beside the planes,
   and a prism's section is that ring clipped by the upright walls through
   `geom::intersect_regions`, which keeps lines and arcs exact; `NicheShape::Section` then
   carries a ring with arcs, so `FillMode::Shape` classifies the frame's own radius and the
   created panel is `Rect` with `CornerFeatureKind::Radius`. The chord planes stay the cell's
   own walls for the probes, the corners and the largest fit, so nothing that is safe today
   moves. The ghost draws the outline's own ring rather than the chord polygon — sampled at the
   shell's display tolerance, the way the frame's footprint already is — so what the maker sees
   is the radius the history records.
  Done: Tests: a rounded frame gives a section with one arc of the frame's radius and a Shape
   plan that is `Rect` with that radius; a panel standing across the arc clips it into a line
   and a shorter arc of the same radius; the created panel's stored outline carries the radius;
   the box and the chamfer cases keep today's answers; `cargo xtask ci` is green.
  `files: crates/model/src/project/niche.rs,crates/model/src/project/fill.rs,crates/geom/src/ring.rs,app/src/fill_gizmo.rs,crates/ui/src/void.rs` — `b61776b`

- `[x]` **N29** the niche starts from the frame's footprint, so a panel in a cut-corner case takes its shape
  Why: The owner: when the frame's shape is not a parallelepiped, the panel that reads the niche
  must take the frame's shape, and the niche tool probably needs reworking. The frame reserves
  a footprint (ADR 0159: a rectangle, cut corners, or a drawn ring), but `Project::niche` seeds
  its cell from the envelope's six planes
  (`Cell::envelope(envelope.local_max - envelope.local_min)`), so the cut-away corner or the
  drawn ring is not a wall: a fill in such a case grows its board into space the frame does not
  reserve, and `FillMode::Fit` answers a rectangle that is not inside the case. N10's Done
  never covered a non-box frame.
  Shape: The cell starts from the frame's own section, not its box: the footprint's ring
  (`Footprint::outline`) becomes the seed polygon, its edges are planes, and every probe keeps
  clipping. `Niche::section()` then answers the footprint's section intersected with the walls,
  so `FillMode::Shape` gives the case's own outline — a cut corner, a rounded corner, a drawn
  ring — and `Fit` the largest rectangle inside it; `classify_outline` already turns a chamfer
  or a radius into a standard panel, so a corner cabinet keeps `Rect` with one corner feature.
  A footprint whose ring is not convex is refused for a fill with a sentence, because the niche
  is one convex cell (ADR 0106); `NicheShape` gains a case only if a cut whose section varies
  with height needs one, measured first and recorded in `plan/notes/N29.md`.
  Done: Tests: a case with one 45-degree cut gives a niche whose section is the cut ring and a Fit
  rectangle inside it; a drawn-ring case gives the ring; the created panel's world points lie
  inside the footprint; a non-convex footprint is a readable refusal and never a board outside
  the case; the box case keeps today's answers; `cargo xtask ci` is green.
  `files: crates/model/src/project/niche.rs,crates/model/src/project/fill.rs,crates/model/src/container.rs,crates/ui/src/void.rs,app/src/fill_gizmo.rs` — `797d740`

- `[x]` **U127** the three panel classes are named with the shop's own words
  Why: The owner asks whether the panel classes carry shared names and, if not, to hoist them
   and call them Стойка, Горизонт, Стенка. They are already hoisted: every row of the registry
   carries a Message (crates/model/src/class.rs, ClassRow::label), and the three pairs live in
   one table in crates/text/src/messages.rs, so no surface writes them. What the words say is
   the defect: «Вертикальная панель», «Горизонтальная панель» and «Задняя стенка» describe an
   orientation, so a parts list, the class picker and the creation menu read a drawing instead
   of naming a part the shop names.
  Shape: The three labels become the shop's own words: ClassVerticalPanel is «Стойка»
   (Upright), ClassHorizontalPanel is «Горизонт» (Horizontal) and ClassBackPanel is «Стенка»
   (Back). The aliases keep every synonym the picker searches — боковина, перегородка, полка,
   днище, крыша, стенка — so nothing is lost from a search. docs/domain/classes.md §10 follows
   the table, the export golden package is regenerated because the label is a column of the
   order package, and the UI tests that draw the old words (the picker, the properties card,
   the scene tree's bracketed class) follow the new ones. The class codes, slugs, traits and
   hosts do not move: this is the word only.
  Done: One table holds the three words and every surface prints them; the picker finds
   «Стойка», «Горизонт» and «Стенка» and still finds боковина, полка and стенка; the tree's
   bracketed class and the properties card read the new words; the order package's class table
   carries Upright, Horizontal and Back and the golden matches; the class code tests still pass
   unchanged; cargo xtask ci is green.
  `files: crates/text/src/messages.rs,crates/model/src/class.rs,docs/domain/classes.md,crates/export/tests/golden/package/classes.csv` — `0c5e5e7`

- `[x]` **U117** the contour panel and the niche-fit panel have artwork of their own
  Why: The owner: the contour panel's icon is a shelf whose one side is a wave, and the panel that
  fits the niche's shape is a board with a bevel and a rounding. Today
  `furniture.panels.contour` draws `scene::panel.svg`, the same isometric board as the fill
  cells, and both Shape methods draw the generic `contour::POLYGON`, so a maker cannot tell the
  free outline from the niche-fit build and the two method rows share a glyph that says neither
  fit nor shape.
  Shape: `panel.svg` is redrawn as the wavy shelf — isometric, one long side a wave, the other three
  straight, one ink and the two tone steps — and a new `panel-shape.svg` draws the bevelled
  board: one corner cut at an angle, the opposite corner rounded, so both read at 16 pt. The
  contour cell keeps `scene::PANEL`; `FILL_POST_SHAPE` and `FILL_SHELF_SHAPE` point at the new
  constant and `contour::POLYGON` leaves the furniture table. Both files follow
  `assets/README.md`, gain their row in the `scene` theme table, and the icon test that every
  theme file loads and is non-empty covers them.
  Done: The contour cell draws the wavy shelf and both Shape rows draw the bevelled board;
  `POLYGON` no longer names a furniture build; the theme table lists both files; the icon test
  passes and `cargo xtask ci` is green.
  `files: assets/icons/scene/panel.svg,crates/ui/src/toolbars/spec.rs,crates/ui/src/icons.rs,assets/README.md` — `032712d`

- `[x]` **N28** a wall fills the niche's width and height, so a back board is born from the gap
  Why: The owner asks for a wall tool — a furniture panel in the frontal plane — beside the post
  and the shelf, and answered that overlay or inset («накладная»/«вкладная») is not the tool's
  question: the tool creates the frontal panel and the mounting is a property chosen later.
  The fill trait has exactly two pairs today (`10.10`, h+d for a post, `10.11`, w+d for a
  shelf) and the table's frontal sheet part, `10.12` back panel, carries `fill —` with the
  editor rule «no void fill», so the board in the frontal plane can only be drawn or typed,
  never created from the space it closes. The class table is the one statement of that rule,
  so the request changes the table, not only the toolbar.
  Shape: A third `Fill::WidthAndHeight`; the `10.12` row gains `w+h` and its editor row becomes «no
  banding command, offered by the void tool for a width+height fill», with «стенка» among its
  aliases. A tool `furniture.panels.wall` (label «Стенка» / Wall) sits in the Panels group
  beside the post and the shelf with the same two methods, Fit and Shape, the same ghost and
  the same `panel.create` click; its thickness is the material's (the default catalogue's
  4 mm sheet, O1) and the section is the niche's frontal cut. The creation asks nothing about
  overlay or inset: the panel is born as the frontal fill and the mounting is a property
  edited afterwards. One new record amends the trait list of ADR 0097 and the fill rule of
  ADR 0099, and `docs/domain/classes.md` §7 and §10 change with it.
  Done: Tests: a bare frame's void gives a frontal panel of the niche's width and height at the
  material's thickness; Fit and Shape take the same two modes and a splayed case gives the
  shaped board; the class row's fill is `WidthAndHeight` and its alias answers «стенка»; the
  tool is one click, one undo entry, the ghost matches the created panel, and no field asks
  overlay or inset; `cargo xtask ci` is green.
  `files: crates/model/src/class.rs,crates/model/src/project/fill.rs,crates/ui/src/toolbars/spec.rs,crates/engine/src/panel_cmds/panel.rs,docs/domain/classes.md` — `e1e281c`

- `[x]` **X95** the post's icon reads as a leg, not as a vertical panel
  Why: Observation, from the owner: the icon of the tool that creates a post must read as a
  rectangular vertical panel; `assets/icons/scene/post.svg` draws a narrow slab whose top face
  dominates, so it reads as a leg or a column beside the shelf and the panel. Expectation: a
  tall rectangular board — the panel face plus its thickness, no top face that turns it into a
  column — clearly the vertical sibling of the shelf and distinct from `panel.svg` and
  `product.svg`.
  Shape: Suspected cause: the drawing was made from the word rather than from the class (`10.10`, a
  vertical panel with a height+depth fill): its footprint is about 5 mm wide on the 24 grid,
  and the style guide's tone rule then makes the small top face the loudest shape. The redraw
  follows the `draw-icon` skill — one ink, the large face in the active tone, the thickness in
  the passive tone, the 24 grid, a 1.5 stroke — and the reference is the vertical panel the
  fill tool creates, not a leg. The file, its name and its constant stay, so no code changes.
  Done: The file redraws as a vertical rectangular panel; it renders at 16 and 20 pt in both themes
  from the one ink; the theme's file-loading test still passes; the owner confirms the glyph
  reads as a post beside the shelf.
  `files: assets/icons/scene/post.svg,assets/README.md,assets/icons/STYLE_GUIDE.md` — `e1f3e72`

- `[x]` **U119** two snap kinds: 2.5D drops the perpendicular onto the tool's plane, 3D gives every tool the point itself
  Why: The owner's report, three screenshots: the marker of a snap stands on the 3D candidate
   while the point the sketch stores is its foot on the work plane, so the preview edge and the
   L and angle plates land 150-180 px away from what the marker names; the contour editor and
   the vertex editor ask the resolver nothing at all. U116 made the footprint the one answer
   for every tool and T17 moved only the marker, so the same defect came back as a second
   report. The owner asked for two snap kinds: a 2.5D snap that drops the perpendicular onto
   the tool's plane, for work on a top view, and a full 3D snap every tool reads the same way.
  Shape: One workspace value model::SnapMode (Space is 3D, Foot is 2.5D) beside the kinds, and
   one request value model::SnapTarget the tool declares: Free (the tool takes the point where
   it is: the ruler, a vertex edit), Foot (2.5D: a candidate captures from anywhere and the
   answer is its perpendicular foot), InPlane (3D: only a candidate in the tool's plane
   captures, and the answer is that point). The resolver applies the target where the candidate
   is accepted, so the answer is always the point the tool stores and the marker is drawn at
   the answer: the split of U116/T17 disappears by construction. The sketch and the contour
   edit declare a plane target from the mode; in 3D a sketch draws on the plane of the face
   under its first click, so its own figure's corners lie in it. The Snaps group gains one mode
   cell (two drawings) and the Settings page one row; the value is written to the workspace
   file like the kinds. Every point-placing tool is tested against the same table: marker
   screen equals the placed point's screen, the placed point equals the candidate in 3D and the
   foot in 2.5D, and a tool with no plane is unaffected by the mode.
  Done: Tests: for the same pointer over a board 18 mm above the planes, the sketch in 3D
   captures nothing off its plane and the sketch in 2.5D lands on the foot; the ruler answers
   the candidate in both modes; the marker's screen position equals the placed point's screen
   position for every tool and mode in the table; the mode cell and its Settings row survive a
   restart; one offscreen shot of the sketch overlay shows the marker on the end of the
   preview. The three screenshots of the report stop being reproducible in a frame test.
  `files: crates/model/src/project/snap.rs,crates/model/src/project/move_query.rs,crates/ui/src/settings.rs,crates/ui/src/toolbars/spec.rs,app/src/gizmo_math.rs,app/src/draw_gizmo.rs,app/src/measure_gizmo.rs,app/src/contour_gizmo.rs,app/src/vertex_gizmo.rs` — `e0ec7e2`

- `[x]` **T17** a snap answers the candidate the eye sees: the near side, scaled to its own depth, marked where it is
  `files: crates/model/src/project/snap.rs,app/src/draw_gizmo.rs,app/src/gizmo_math.rs,app/src/frame_tests.rs` — `8fdd8ad`

- `[x]` **T16** a master cell turns every snap on or off in one click
  `files: crates/model/src/project/snap.rs,crates/ui/src/toolbars/spec.rs,crates/ui/src/toolbars/ready.rs,crates/text/src/messages.rs,assets/icons/view/snap-all.svg,app/src/document.rs` — `506e188`

- `[x]` **U116** the snaps are a set: endpoint, midpoint, centre, on-edge, intersection, perpendicular and the grid, each with a marker
  Why: `view.snaps` holds one switch, the grid, and the U91 note says the endpoint, the axis and
  the object snaps are what the group waits for; today the drawing and fill tools carry their
  own 2D snap (draft ends, axis lock, grid) and the move tool carries `SnapSettings` for
  surfaces, so the same mechanism exists twice and the owner asks for one set of scene snaps
  every tool reads. Two mechanisms are two copies (ADR 0118).
  Shape: One atom answers the snapped point and the kind of snap from the pointer's ray: vertex,
  midpoint, arc or circle centre, a point on an edge or a face, the intersection of two edges,
  a perpendicular foot and a tangent point in a sketch plane, the grid and the world axes. It
  reads candidate geometry from `Project` through the existing queries — panel corners, path
  vertices and segment midpoints, primitive and bounds centres, the probe's face, the frame's
  corners — and falls back to the ray's own point. Every snapping tool consumes it: the draw
  gizmo, the fill and niche ghost, the ruler, the move and the box tool. Each kind has a
  toggle in the View tab's Snaps group (`view.snaps.vertex`, …, beside `view.snaps.grid`) and
  a row in the Settings page's Snaps section with the N21 tolerance; the marker is one glyph
  per kind drawn at the snapped point in the theme's ink, and a typed number still outranks
  the snap. The bar's readout names the kind, and stays after U115.
  Done: Tests: a click near a panel corner snaps to it and reports the vertex kind; the midpoint,
  the centre, an edge point, an intersection and a perpendicular foot come from the same
  resolver; a disabled kind never captures and the tolerance decides; typing a number keeps it
  and zero returns to the pointer; each kind draws its marker and the toggles survive a restart
  in the workspace; `cargo xtask ci` is green.
  `files: app/src/gizmo_math.rs,app/src/draw_gizmo.rs,crates/model/src/project/move_query.rs,crates/ui/src/toolbars/spec.rs,crates/ui/src/settings.rs,crates/text/src/messages.rs` — `15f10f8`

- `[x]` **T15** T15 a contour boolean took a body and left a drawing
  Why: The owner subtracted a cylinder from a block and got a contour instead of a body: he
   pressed the Sketch tab's cells, which since X98 accepted a body's own profile as an operand
   — so the operation combined the two profiles, created a drawing ('Вычесть 1') and consumed
   both bodies. Two groups with one caption ('Booleans') on two tabs made the wrong one look
   right.
  Shape: A contour boolean's operand is a drawing: a path object's chain and nothing else, so a
   body is refused with a sentence that says its kind. The body case is the Model tab's
   booleans, on solids (ADR 0197). The sketch group is captioned 'Contours', and a body
   selection makes its cells say where bodies are cut instead of sitting dead.
  Done: Tests: a body operand is refused and nothing is written; the armed ring mode arms on a
   drawn ring and not on a body, while the body mode arms on the same selection; the sketch tab
   captions its group Contours and never the word Booleans
  `files: crates/engine/src/contour_cmds.rs,crates/text/src/messages.rs,crates/ui/src/toolbars/spec.rs,crates/ui/src/toolbars/ready.rs,docs/decisions/0194-a-contour-boolean-is-a-mode-that-stores-a-new-object.md` — `5722e72`

- `[x]` **T14** T14 a cutter whose face lies on the body's face does not cut
  Why: The owner's second scene did not subtract at all: the block and the cylinder shared
   their bottom face — the cylinder was drawn on the block's own surface — and the kernel
   answers a boolean between bodies that share a face with nothing ('Difference produced no
   solid'), so the block was a diagnostic and the picture read as 'it does not cut'. The
   overlap was real; the coincidence was the failure.
  Shape: A cutter's sweep starts one micrometre below and stops one micrometre above its own
   ends, the same trade the panel cutouts and the end bevel already make; the body being cut is
   never extended. The three boolean cells also say what they wait for when the selection is a
   primitive, instead of a dead cell.
  Done: Tests: a cutter whose bottom face lies on the body's bottom face cuts, and the same
   test fails with the overshoot removed; a primitive selection makes the cells name what they
   wait for
  `files: crates/param/src/constructive.rs,crates/ui/src/toolbars/ready.rs` — `e2888c1`

- `[x]` **T13** T13 a scene from another build names its schema before its fields
  Why: A scene from another build reported the first field that moved — 'invalid type: integer
   6, expected struct BooleanToolWire' — instead of the schema it was written by, so a person
   upgrading reads a broken field where the answer is a version.
  Shape: The envelope reads the document as a value, checks its schema_version, and only then
   parses the tree; the error names the version found, or says it is missing.
  Done: Tests: a document from another schema whose payload is from the older layout reports
   the unsupported schema, not a field
  `files: crates/project/src/lib.rs,crates/project/tests/scene_file.rs` — `d8d296c`

- `[x]` **T12** W3 a body boolean freezes the shape it cuts with and spends its cutter
  Why: The owner's scene showed why a live tool reference reads wrong: the cutter stayed drawn,
   so the scene was two overlapping bodies instead of one cut body, and dragging the cutter
   moved the hole. Both are one decision — a live operand is a second body in everything but
   name — and the owner ruled for a baked result.
  Shape: Feature::Boolean carries BooleanTool { name, body, placement } frozen at apply time,
   so a step is self-contained. The command spends the cutter's node in the same revision and
   undo entry unless the body is marked a tool (Object::is_tool, now reachable from the object
   card and object.tool.set); the mark also lets a tool pass through parts, which is how a
   cutter reaches the body it cuts. Schema 31.
  Done: Tests: a step keeps the cutter's shape and name through the file; applying spends the
   cutter in one revision and undo brings it back; a marked cutter survives and cuts a second
   body; removing a step never returns a spent cutter; a nested shape deeper than
   MAX_BOOLEAN_DEPTH is refused; a marked tool sinks into a body while an unmarked one may not;
   a body whose cut leaves no solid is a diagnostic and the scene keeps drawing
  `files: crates/model/src/object.rs,crates/engine/src/object_cmds.rs,crates/ui/src/editor/boolean.rs,crates/ui/src/object_card.rs,app/src/scene_build.rs,docs/decisions/0197-a-body-boolean-is-a-step-that-names-its-tool.md` — `ae81fdd`

- `[x]` **T11** W2 a boolean whose tool misses the body freezes the scene, and a cutter cannot enter the body it cuts
  Why: The owner's scene froze after a boolean whose tool no longer met the body: one node the
   kernel refused failed the whole evaluation, so the picture stayed at the last frame that
   built and a move showed only its handles. The placement guard also refused the move that a
   boolean needs, because a cutter could not enter the body it cuts.
  Shape: A node the kernel refuses is a diagnostic on that node and the rest of the scene keeps
   drawing; the armed boolean refuses a preview that is not a solid; a boolean pair is one
   shape for the guard and the drag, so the cutter may be carried into the body it cuts.
  Done: Tests: a body whose boolean leaves no solid is reported and the rest of the scene draws
   and follows a move; the message goes when the scene builds again; an armed boolean whose
   result is not a solid refuses Enter and writes nothing; a cutter sinks into the body it cuts
   while every other part keeps the resting rule
  `files: app/src/scene_build.rs,app/src/document.rs,crates/model/src/project/move_query.rs` — `5b3cef7`

- `[x]` **J4** a batch is one edit scope, and a dry run is a plan a person reads
  Why: ADR 0183 gave a recipe one edit scope, all or nothing and a `dry_run` that writes
   nothing, and ADR 0190 makes the plan a report a person approves; both live in the command
   line today, keyed to a file on disk, so the assistant cannot use them on the document a
   person has open. Nor can they describe what a failed batch left behind.
  Shape: The recipe run becomes a session operation with `atomic` and `dry_run` as parameters,
   reporting what would be or was created, changed and removed plus the refusals; the CLI and
   the MCP tool call the one function, so the two answers cannot disagree. A failed step
   reports what applied and what rolled back, and never claims an atomicity it does not have.
  Done: A test dispatches a three-step batch and asserts one undo entry restores the document;
   a batch whose second step fails leaves the document untouched and names the step; `dry_run`
   reports the three creations while neither the revision nor the history moves.
  `files: crates/engine/src/session.rs,app/src/cli/recipe.rs` — `528055a`

- `[x]` **W1** a boolean between two bodies is a feature of the constructive object
  Why: The owner asks for the standard boolean set over bodies. The kernel port has
  `SolidKernel::boolean`, `SolidPlan` already carries boolean steps (ADR 0041), and
  `docs/domain/geometry.md` names a boolean with another object as the next feature, but the
  document's `Feature` holds one `Extrude`, so no body can be cut, joined or intersected from
  the UI and `model.booleans` stays planned. The owner also asks that the source object work
  as a reusable tool: the cutter is not spent by the operation and may cut several bodies.
  Shape: `Feature::Boolean { op, tool }` appended after the extrusion, where `tool` names another
  constructive object node; the pilot validates a missing tool, a self-reference and a cycle on
  load with a readable error. The tool node is never consumed: it stays in the tree and may
  serve several bodies, the result re-derives when the tool moves or changes, and the hidden
  state keeps an invisible cutter out of the picture, so one cutter cuts many bodies and a
  second body takes the same tool as a second undo entry; `object.collapse` bakes one body when
  a maker wants a one-shot result. `param` compiles the list into `SolidPlan` steps against the
  tool's own plan, and the mesh cache keys on both revisions, so a changed tool re-meshes the
  result and an unrelated move does not. The schema version moves with the new feature; a file
  that names an unknown operation is an error, never a silent skip. The three tool cells become
  live: click the target, click the tool, preview through ADR 0093, Enter applies, Escape
  cancels, one undo entry; `object.boolean.set` and `object.boolean.remove` are the commands and
  the object card lists the feature with the tool's name and a remove button.
  Done: Tests: a union of two overlapping boxes has the union's volume within tolerance, a subtract
  cuts the tool's volume out and an intersect keeps the overlap; one cutter serves two bodies and
  moving or editing the cutter re-meshes both, while deleting a target leaves the cutter and a
  hidden cutter stays in the file; a re-mesh follows a change of either body and not an unrelated
  move; a missing tool, a self-reference and a three-node cycle are readable errors; the three
  cells arm the tool and the preview writes no revision; one commit is one undo entry;
  `cargo xtask ci` is green.
  `files: crates/model/src/object.rs,crates/param/src/solid.rs,crates/engine/src/object_cmds.rs,crates/mesh/src/lib.rs,crates/ui/src/toolbars/spec.rs,docs/decisions/README.md` — `4ee1b09`

- `[x]` **J3** a question about the scene is one tool, and its answers are resources
  Why: `z3l query` answers five questions on the command line (ADR 0183), and a model that
   shells out for state cannot see what its own last call did. MCP carries both a call and a
   read, and the read is the half that makes a turn cheap: the tree, the parts table, the
   diagnostics and the envelope change only when the document does.
  Shape: The five reports become one `query` tool with a typed selector, and the stable ones
   also become resources read by URI. Each reuses the derivation that already owns the answer,
   and the report envelope keeps the query, the file and the revision it read, so a stored
   answer can say what it is about. Nothing on this surface writes.
  Done: A test lists the resources and asserts the tree resource equals the same derivation
   read through `z3l query tree`; an unknown selector is a readable refusal; a query leaves the
   revision and the history untouched.
  `files: app/src/cli/query.rs,crates/engine/src/session.rs` — `b5c9d7f`

- `[x]` **X98** a body's profile is a contour a boolean can take
  Why: The extrude cell rewrites a drawn ring into a body in place (`extrude_object_path` keeps
   the node and swaps its payload), and a boolean then refuses that node: `ring_in_base` asks
   `Project::object_path`, which answers `NotAPathObject` for a constructive payload. The
   maker's whole habit — draw a square, extrude it, draw a circle, cut one out of the other —
   ends in 'node 2 is not a drawn contour'. `/home/alx/scene.z3l` holds exactly that: two
   extruded bodies and a cone, and both bodies are refused as operands.
  Shape: A body owns its profile: `Constructive::path` is the same closed chain a path object
   stores, and `ContourBooleanPlan` only needs a ring in the base's frame. The operand reader
   takes a path object or a constructive body and reads `Constructive::path` for the second, so
   the operation works on the profile wherever the ring lives. The result stays a drawing — one
   ring or a contour set — because a boolean over profiles is 2D; a boolean over the solids is
   W1's feature list. The cells' readiness check reads the same helper, so the three cells
   enable on a body exactly as on a drawing.
  Done: Tests: a union and an intersection of two extruded bodies store a drawing whose rings
   match the profiles, and both bodies are consumed or kept by the tool mark; a constructive
   body and a drawn ring combine in one operation; the cells enable on a selected body and stay
   off on a primitive, a mesh and a panel; the refusal for a node with no ring names that node.
   `cargo xtask ci` is green.
  `files: crates/engine/src/contour_cmds.rs,crates/model/src/object.rs,crates/ui/src/toolbars/ready.rs,crates/ui/src/toolbars.rs,crates/ui/src/editor/ribbon.rs,crates/ui/src/editor/boolean.rs` — `f8411d9`

- `[x]` **G3** the three contour booleans run on two closed rings and store one
  Why: `sketch.booleans` is a planned group: the exact 2D booleans of ADR 0043 exist in
  `geom::boolean` and the panel core already unions its cutouts through them, but no tool
  reaches them, so a maker cannot union two drawn figures, cut one ring with another or keep
  their intersection; the artwork has been in the contour theme since U69, and M71's command
  bar was built for exactly this previewing operation.
  Shape: Three commands in `engine` — `contour.boolean.union`, `.subtract`, `.intersect` — take
  a base ring, one or more rings beside it and a name; the owner's rule decides the rest (ADR
  0194). The result is a **new object** in the base's container and frame: one ring is a
  `Path`, several are a contour set (`Geometry::Contours`, a flat drawing that draws one chain
  per ring). The sources are consumed in the same command and the same undo entry, except an
  object marked as a **tool**: the mark is a field of the object and a stamp that survives the
  operation, never a live operand. A hole is an area rather than a ring, so a subtraction
  whose cutter never crosses the outer boundary creates nothing and says so, as an empty
  intersection and a result equal to one operand do; a refusal writes nothing. A panel outline
  is never an operand. The operation is a mode: the three cells arm it, the picks are the
  selection, the result draws before the commit in place of the base ring through the session
  overlay (ADR 0093), and `ContourBooleanPlan` is the same calculation without the write, so
  the frame and the stored object cannot disagree.
  Done: Tests: a union of two overlapping rings stores one path object and one undo entry that
  puts both sources back; a subtraction opens a notch into one ring; an intersection keeps
  only the shared area; a subtraction that would leave a hole, an empty intersection and a
  pair of rings that never meet are readable refusals that write nothing; an open chain is
  neither enabled nor stored; rings in different frames land in the base frame and two
  separate pieces become a contour set; a tool-marked ring survives while an unmarked one is
  consumed; the plan computes the same geometry the command stores and moves no revision; the
  three cells draw their icons and arm the mode, a second press drops it, the preview draws in
  place of the base ring and the card's check or Enter stores one object
  (`crates/ui/src/editor/tests.rs`, `app/src/frame_tests.rs`). ADR 0194 and the schema are in
  the change (schema 29: `Contours` and the object's `tool` flag); `cargo xtask ci` is green.
  `files: crates/geom/src/boolean.rs,crates/engine/src/object_cmds.rs,crates/engine/src/panel_cmds/panel.rs,crates/model/src/object.rs,crates/ui/src/toolbars/spec.rs,crates/ui/src/draw.rs` — `658ed5a`

- `[x]` **J2** a command says what it takes, so a model can call it
  Why: `z3l commands --json` prints an id, a label and what a command creates, and nothing
   about its parameters (ADR 0183), so a caller writes the parameters from the command's own
   source and learns them from a refusal; `plan/debt.md` carries the gap. A model cannot
   discover fifty typed structs that way, and a hand-written field table is what ADR 0185
   refuses: nothing would check it against the struct it describes.
  Shape: `schemars` derives `JsonSchema` on the typed parameter structs in `engine`, which is
   where they live; `CommandSpec` gains the schema beside the id, the label and the creation
   level, so one accessor feeds the CLI, the documentation and the model. `commands --json`
   prints it, and the test asserts that every command whose parameters are not the unit type
   yields a schema whose `required` set is its struct's. `enabled` prints its reason on the
   same surface, because a disabled command with no sentence is a mystery.
  Done: `z3l commands --json` prints a schema for every command that takes parameters; a test
   fails when a struct gains a required field and its schema does not; the `plan/debt.md` entry
   closes; `cargo xtask ci` is green.
  `files: crates/engine/src/commands.rs,crates/engine/Cargo.toml,crates/units/src/lib.rs,crates/model/src/contour.rs,app/src/cli/commands.rs,docs/decisions/0195-the-parameter-schema-derives-where-its-type-lives.md` — `3acda02`

- `[x]` **U115** the status bar reports and no longer carries a control
  Why: The owner: every instrument leaves the bottom status bar and moves to a toolbar or the top,
  where it stays within reach; the bar reports, it does not act. Today it holds the five-cell
  transform band, the contour's along/free switch with Apply and Cancel, the draft's Close,
  Finish and Cancel, the cross that clears the creation parent, the niche and navigation
  Done, and the snap toggle — nine controls in one thin row, each competing with the readout
  beside it (and with X94's overlap).
  Shape: The place of each control is decided by the `.pi/skills/place-capability` rows and places,
  not by hand: the five transform modes become one band in the header's right cluster beside
  the ribbon and panel switches, always visible and five keys unchanged; the snap toggle
  keeps its `view.snaps.grid` row and moves to the View tab's Snaps group, which already
  draws it, and the bar keeps a readout only; the draft and contour actions move to the armed
  tool's card and to the command bar M71 built, so the row that names the tool holds its two
  buttons; the cross of the creation parent moves to the container card; the niche and
  navigation Done disappear, because Escape already ends both and the hint says so. The bar
  keeps three zones of text — the armed tool and step, the selection or measured value, the
  window's readouts — and every moved capability keeps its id, key, label and icon through
  its row. No new `Place`; no ADR for a reversible move.
  Done: The bar draws no button, toggle or band in any state; each moved control is reachable from
  its new place and answers the same key and command; the inventory rows name the places that
  draw them and `cargo xtask ui-rules` is green; a headless test drives the bar in an armed
  draft, an armed contour and an idle frame and finds labels only; the status bar's `//!`
  says what it owns; `cargo xtask ci` is green.
  `files: app/src/status_bar.rs,app/src/header.rs,crates/ui/src/toolbars/spec.rs,crates/ui/src/inventory.rs,crates/ui/src/transform.rs,crates/text/src/messages.rs` — `f24506d`

- `[x]` **X94** the status bar's three zones draw over one another
  Why: Observation, from the owner: the bottom status bar's zones draw over one another and the
  row reads as one run of overlapping text and buttons. Expectation: each zone stays inside
  its own rectangle — the command on the left at its natural width, the centre elided, the
  right readouts at their reserve — and no shape is painted under another.
  Shape: Suspected cause: `status_row_ui` splits the row into `row - right` and `right`, but the
  left zone draws the five-cell transform band and up to three buttons at their natural width
  inside a fixed `allocate_ui_with_layout` width, and only `hint()` truncates its own label,
  so an armed contour or draft can paint past the split; the right zone is a separate
  allocation starting at the same edge. The 1024 px test asserts that each zone drew
  something and never that a shape stayed inside its rect. The cause is confirmed by a test
  before the fix.
  Done: A regression test drives the row at the narrowest window in both languages with a draft, a
  contour edit and a long selection armed, and asserts that no drawn shape crosses the
  boundary between zones; the bar still draws its three zones at 1024 px; `cargo xtask ci` is
  green.
  `files: app/src/status_bar.rs,crates/ui/src/theme.rs` — `342c9dd`

- `[x]` **U118** the five scene shading styles are one band, and each split view has an icon
  Why: The owner: the view buttons in the bottom toolbar mean the scene's shading styles —
  wireframe, translucent and the rest — and they must be grouped; and the split-view buttons
  (one view, two, four) carry text only and need their own icons. Today `style_buttons` draws
  the five cells as an unnamed run between two dividers, so the set reads as five separate
  switches rather than one choice, and `layout_popover` lists four text rows behind the single
  generic `layout.svg`.
  Shape: The five shades become one band in the anatomy the transform band already uses (ADR 0113):
  states of one value are one control, so the cells touch with no gap, sit in one tinted frame,
  the view's style draws pressed and one divider borders the band on either side; the group's
  accessible name and hover line say it is the shading, not five switches. The four split
  choices get artwork of their own under `assets/icons/view/` — one view, two columns, two
  rows, four views — drawn with the `draw-icon` skill, listed in `assets/README.md` and named in
  `icons::view`. `LayoutKind` gains `icon()`, `layout_popover` draws each row as glyph plus name
  the way `preset_row` does, and the cluster's layout cell draws the active layout's icon
  instead of the generic one, so the current split reads without opening the popover. No ADR:
  the band copies a decided control, and the four drawings are reversible.
  Done: The five styles draw as one band with the active cell pressed and one accessible name; the
  four layout choices draw their own glyphs in the popover and the cluster's layout cell shows
  the active one; every new file loads, the theme table lists the four rows, and a headless test
  drives the cluster and reads the band's order and the chosen style; `cargo xtask ci` is green.
  `files: app/src/view_cluster.rs,app/src/view_layout.rs,crates/ui/src/display.rs,crates/ui/src/icons.rs,assets/icons/view,assets/README.md,crates/text/src/messages.rs` — `eb14b3b`

- `[x]` **O9** selection walks six steps and says why
  Why: A plug must follow the corpus it decorates, and the shop reasons in families, not in
   RGB.
  Shape: Six ordered steps ending in a named diagnostic, family equality then rank, the
   person's explicit choice stored on the node, results cached by revision.
  Done: An oak corpus picks an oak plug, a white corpus re-picks it, and a miss names the step
   that failed.
  `files: crates/catalog/src/view.rs,crates/engine/src/resolve.rs,crates/ui/src/panel_card.rs` — `495b17d`

- `[x]` **O8** prices carry provenance and stock is an overlay
  Why: Prices go stale and arrive from outside; stock on hand is not a property of an item.
  Shape: Price with provenance and unit from the kind, a batched import as one history entry,
   an on-hand overlay package, external keys with a system registry, a freshness notice.
  Done: A CSV batch writes one history entry, and a price without a usable currency is refused.
  `files: crates/catalog/src/view.rs,crates/export/src/rows.rs,app/src/settings_store.rs` — `495b17d`

- `[x]` **O10** holes are derived from the hardware that causes them
  Why: A hole belongs to the hardware that causes it, and a panel must not store one.
  Shape: Drilling objects resolved through instances, intersected with the panel body, ordered
   in panel-local coordinates, cached by panel, placements and revision.
  Done: A known hinge on a known door yields an exact hole set at exact coordinates, and an
   untouched panel is not recomputed.
  `files: crates/model/src/panel/hole.rs,crates/mesh/src/lib.rs,crates/geom/src/ring.rs` — `495b17d`

- `[x]` **X93** a deep crossing of two boards is invisible to the contact port, so the carry and the turn pass through it
  Why: In the owner's own scene two boards cross by 60 × 60 × 100 mm and the object carry
   answers `blocked=none`: parry's `contact` reads the pair as touching (`dist = 0.0`) while
   its `intersection_test` reads a real intersection, and `contact-parry::penetration` treats
   `dist >= 0` as "no penetration", so `MoveRule::blocked_at` skips the pair. The rule asks
   only the destination of a frame, so at 60 fps some frame lands in a shallow overlap, where
   parry answers the true depth and the piece stops, while a hand that jumps 30–50 mm between
   frames lands every time in the crossed place and the body goes through — which is what the
   owner saw under Wine and read as "no solid bodies". The object turn asks the same port for
   the same reason (X88).
  Shape: The port stops reading a non-negative distance as proof that nothing is inside:
   `penetration` asks `intersection_test` as well, and a pair that intersects answers a depth
   from a manifold query instead of `None`, so `overlap`, `sunk` and the write guard keep one
   reading. The tests are the ones this defect lacked: a port test with two perpendicular
   boards crossing 60 × 60 × 100 mm, a model test that `blocked_at` stops the carry at that
   place, a model test that a destination 50 mm past the near face — the quick hand of ADR 0172
   — is refused, and the same pair asked through the rotate rule and `resting_conflict`, so the
   turn is covered by the port fix and not by a second code path. No new dependency.
  Done: A carry of one board into another stops at its face however far the pointer travelled
   since the last frame; the port answers a real depth for a crossed pair; the object turn
   stops where the carry does, proven by the same pair; the gate is green.
  `files: crates/contact-parry/src/lib.rs,crates/model/src/project/move_query.rs,crates/geom/src/contact.rs` — `7af290a`

- `[x]` **J1** the editor can be driven from the command line: list its commands, run a recipe, ask the scene a question
  Why: The assistant and the prototype expander both need the document without a window, and
   only export reaches the engine from the command line today. A generator that writes the
   scene file directly bypasses Session::dispatch, so it escapes undo, validation and the
   command gate.
  Shape: commands --json prints an id, a label and the shape of its parameters; run <scene>
   --commands <jsonl> [--out <scene>] [--dry-run] opens one session, dispatches each line,
   groups them as one undo entry and writes once; query <scene>
   tree|box|niche|parts|diagnostics [--id <id>] prints the report as JSON. Reuse
   Session::dispatch and SceneFile: no second mutation path.
  Done: A CLI test builds a fixture scene from a three-line recipe in one undo entry, --dry-run
   leaves the file untouched, and query tree prints the ids the fixture created.
  `files: app/src/cli.rs,app/src/main.rs,crates/engine/src/` — `31c8e0c`

- `[x]` **X88** the object rotate tool turns a body about its pivot and stops where the bodies stop
  Why: The owner asked for a rotation tool that honours the bodies: turning a door into its
   carcass must stop at the frame, and the simulation of an opening front needs the same rule
   (owner, 2026-11-19).
  Shape: A fifth transform mode, object rotate, beside rotate: the rings turn the selection
   about its pivot and stop where a body meets another, read from the contact port. A rotate
   rule on the project answers a turn the way the move rule answers a carry - the destination
   first, then a bisection of the angle against the same free-place predicate - and it reuses
   the mover, obstacle and measured values, so the drag, the release and the write read one
   measurement. The inventory carries the row, the key and the words; no icon until the artwork
   exists.
  Done: A turn of a board into a neighbour stops on its face and the log names it; a turn away
   from it is granted whole; a free rotation still passes through (ADR 0180); the gate is
   green.
  `files: crates/model/src/project/move_query.rs, crates/model/src/project/mod.rs, crates/ui/src/transform.rs, crates/ui/src/inventory.rs, app/src/rotate_gizmo.rs, app/src/gizmo_math.rs, app/src/document.rs, crates/text/src/messages.rs` — `0d28e62`

- `[x]` **X92** the probe reads a body the boxes cannot describe, and no other
  Why: X90 delivered the port's ray () and the rule's lazy bodies, but measuring a cell against
   the port moved an ordinary cell's plane by rounding and broke the fill ghost: a cell is
   where a board is cut, so the reading needs a test of its own before it ships (found in X90,
   ADR 0181).
  Shape: The probe asks the port only for a body the boxes cannot describe — one whose own
   surface leaves a hole or reaches outside its box — and keeps the box reading everywhere
   else, decided once per surface when its shape is built. The cell then meets a plate's hole,
   a notched panel and a ball's own side; 's scene proves a ray crosses the hole and stops at
   the floor behind it, and the fill ghost's board test stays green.
  Done: A probe crosses a hole in a plate and stops at the face behind it; an ordinary cell's
   planes are the boxes it always had; the fill ghost keeps following the hand across a board;
   the gate is green.
  `files: crates/model/src/project/niche.rs, crates/model/src/project/contact_shape.rs, crates/project/tests/through_a_hole.rs` — `ba23570`

- `[x]` **X91** opening and saving ask the system file manager instead of a path typed into a field
  Why: The owner reports the open and save path as a text field that misbehaves: one Backspace
   deletes two characters and the cursor moves by two, so a path can be edited only by retyping
   it. A path is chosen in a file manager, not typed into a string (owner, 2026-11-19).
  Shape: The open and save dialogs ask the operating system's own file manager instead of a
   text field: the system picker through a permissive, pure-Rust binding to the platform's
   dialog (the portal on Linux, the native sheet on macOS, the common item dialog on Windows),
   narrowed to the scene extension and started in the folder of the open document. The text
   field and the nearby-scenes list leave with it; the modal keeps the title, the
   open-as-a-new-tab hint and the Cancel button. A dependency that compiles C is refused by the
   rules, so the picker is either an OS binding loaded at run time or a small Rust dialog over
   the platform API, and the choice is recorded in an ADR.
  Done: Open and Save as show the system file manager, filtered to scene files and started
   where the document lives; a cancelled picker writes and opens nothing; the path is never
   typed; the double-delete defect cannot occur because there is no text field; the gate is
   green.
  `files: app/src/file_menu.rs, crates/text/src/messages.rs, crates/ui/src/inventory.rs` — `99a5ef9`

- `[x]` **X90** the probe and the frame budget, the two clauses X85 leaves
  Why: X85 delivered the port, the shapes, the measured drag and the guarded write; its probe
   clause and its frame budget are a separate piece of work that needs its own shape (the port
   has no ray query yet).
  Shape: The probe asks the same shapes: a ray case through the port, a face hit derived from
   the port's answer, and the niche cell measured against the body's own faces; then a
   per-revision shape cache and a broad phase, with a measured budget for a scene of a few
   hundred bodies.
  Done: The niche probe meets a turned body's own face and not the box around it; a rule built
   over a few hundred bodies keeps its frame budget; the gate is green.
  `files: crates/model/src/project/niche.rs, crates/model/src/project/move_query.rs, plan/notes/X85.md` — `5c75c31`

- `[x]` **X89** a scene with a plate that has a hole, to carry a ball through it
  Why: There are no boolean operations in the workspace, so a maker cannot cut a hole to try
   the contact port on. The owner asked for a scene that proves a body passes through a hole in
   another body (owner, 2026-11-19).
  Shape: A scene file under assets/scenes built from a ring mesh: a 300 x 300 plate 10 mm thick
   with a 120 mm square hole through it, a 60 mm ball above the hole and a turned board beside
   it, so the object move can carry the ball down through the hole and stop where the plate's
   own faces stop it. A project-side test writes the file from the model API and reads it back,
   so the scene is verified rather than drawn by hand.
  Done: The scene opens in the editor; the object move carries the ball through the hole and
   the drag is not stopped by the plate; a test builds and re-reads the file; the gate is
   green.
  `files: crates/project/tests/through_a_hole.rs, crates/project/src/lib.rs, crates/model/src/mesh.rs` — `f92b4b8`

- `[x]` **X85** a body is measured by its own surface and not by the box around it
  Why: A turned cone is a box for contact: its invisible cuboid hits a plate long before the
   apex reaches the corner between two plates, which is the owner report of the sixth session.
   Every body is measured by an axis-aligned box, so a surface never lives by its own faces.
   The owner asked for near-physical interaction: any surface lives by its faces, never by the
   box around it.
  Shape: Stage A: a new `contact` port crate (L1, next to `kernel`) with a `Shape` (convex
   polyhedron or triangle mesh), a pose, and four queries — overlap, distance, first touch
   along a direction, penetration depth and normal — implemented by a `contact-parry` adapter
   over parry3d 0.31 (Apache-2.0, pure Rust, glam-based, f64 build): a cone, a cylinder, a ball
   and a convex panel are exact convex shapes, a product keeps its envelope as a shell, a
   notched panel is a triangle mesh, and a non-convex mover is a compound of convex parts.
   `model` builds the shape of a node from its own parametric data — never from the render mesh
   — and `move_query`, `niche` and `resting_conflict` measure the same shapes. The answer keeps
   its meaning (ADR 0174): the destination is still asked whole, the jump still crosses
   material, and the hold still rests the piece on the face first — only what counts as a face
   changes. Stage B: a broad phase and per-revision shape caches so a big scene keeps its frame
   budget. The mesh never decides contact; the rule stays pure and stateless.
  Done: A turned cone reaches with its apex into a corner between two plates as far as its own
   surface allows and stops on the plate face; a ball slips through a hole in a blob when its
   place is clear and rubs the rim when it is not; a cylinder rests its barrel on a face; a box
   and a panel answer exactly as today; the drag, the release guard and the log read one
   measurement; the frame budget is tested; the gate is green.
  `files: crates/geom/src/lib.rs, crates/model/src/project/move_query.rs, crates/model/src/project/surface.rs, crates/model/src/primitive.rs, crates/model/src/project/query.rs` — `df5cf5b`

- `[x]` **X86** a piece already inside another may only come out
  Why: Today a pair the document already holds overlapping is exempt for the whole drag: a
   piece left inside another by a hand edit or a typed coordinate can be dragged deeper as
   easily as out. The owner asked that choosing the object move on such a piece makes it come
   out.
  Shape: The exemption of a pair that already overlaps is kept only while the overlap does not
   grow: the destination is measured against the start depth and refused when it is deeper, so
   every motion of the drag is a way out. The depth is the shared volume the rule already reads
   for a box pair and the penetration EPA answers for hulls.
  Done: A piece standing inside another moves out and never deeper while it still overlaps; a
   pair that only touches is untouched; the gate is green.
  `files: crates/model/src/project/move_query.rs, crates/model/src/project/surface.rs` — `ac84a60`

- `[x]` **X87** an invisible floor stops every body unless the workspace turns it off
  Why: In a perspective or axonometric view a body dragged on a horizontal carry plane can end
   up below the floor, and nothing in the document says there is one: only a floor-bound
   product class keeps its height. The owner wants an invisible floor by default that stops any
   body, with a checkbox that turns it off, and the furniture classes unchanged — a lower
   cabinet already never sinks below the floor.
  Shape: The move rule gains a virtual floor at Z = 0 as a lower bound on every moved body,
   reported as a contact of its own kind so the log says Floor and not a node id. It is a stop
   and not a capture, so it does not depend on the snap planes being on; a floor-bound product
   keeps its class rules exactly as now. The workspace owns the switch — a checkbox beside the
   snapping boxes, a new text message with a hint, default on, persisted with the other
   settings, applied to the next drag and never to the one under the hand (ADR 0146) — and off
   means no floor at all. An ADR records the rule and its scope.
  Done: A body dragged down in a perspective view stops on the invisible floor and the log
   names it; the checkbox turns the floor off for the next drag, costs no undo entry and
   survives a restart; a floor-bound product behaves exactly as before; a wall or ceiling class
   is unaffected; the gate is green.
  `files: crates/model/src/project/move_query.rs, crates/ui/src/settings.rs, crates/text/src/messages.rs, app/src/document.rs, app/src/settings_store.rs, docs/decisions/README.md` — `b369337`

- `[x]` **P17** the plan shows one line per stream, so four worktrees do not hide their work behind an idle state
  Why: The plan holds exactly one live task, so a stream that works its entry leaves the state
   saying idle while four branches move. The worktree rule papers over the gap: the plan is
   written in one checkout and a stream's progress lives only in its commits.
  Shape: state-contract grows a stream: one plan/SESSION.<letter>.md per stream, one
   in-progress entry per stream in the order, and a status line that prints a row per stream.
   The one-writer rule stays for the backlog file itself.
  Done: A gate test accepts one in-progress entry per declared stream and refuses two in the
   same stream, status prints one row per stream, and the backlog stays one file.
  `files: state-contract/src/,plan/BACKLOG.md,xtask/src/main.rs` — `4423489`

- `[x]` **X73** a hidden part is still in the way of the tools
  Why: Observation, from the owner: he switched a frame's facades off in the tree, armed the
  shelf fill, and the ghost stuck in the phantom facades — a part he cannot see still cut the
  void. The owner's rule, given to this entry: a switched-off part is invisible to the eye and
  to the pointer, so a maker reaches and fills the niche behind it, while nothing may pass
  through the part itself — a hidden part "allows building through itself but not being
  intersected": the part placed there stops at the hidden part's own faces. Today the hidden
  set is session view state (`ui::ViewFlags`, whose `hides` walks the parent chain) and only
  the consumers that project the whole tree ask it: the frame builder and the light rig
  (`app/src/scene_build.rs`), picking (`SceneFrame::pick_surface`) and the camera glyphs. The
  model's own measurements walk the document, where the flag has no home: `Project::probe` and
  `Project::niche` measure every panel, object and shell
  (`crates/model/src/project/niche.rs`), the niche atom hands that cell to the fill
  (`crates/ui/src/void.rs`), `move_rule`'s obstacles stop a carried piece at a hidden panel
  (`move_query.rs::obstacle_boxes`), and the exact-distance fields read the same walls. So the
  drawing and the measuring disagree about what is there.
  Shape: Two halves, which land together because either one alone is wrong. **The sight.** One
  visibility value in the model — the nodes the user switched off plus the parent walk that
  makes a hidden container hide its subtree, the walk `ViewFlags::hides` does today — passed
  in the way `SnapSettings` is passed into `move_rule`. Every query that looks at surfaces
  takes it: `probe`, `niche`, the pick, the walls the distance fields measure and the move
  rule's obstacles. The ray then passes a hidden part, the cell behind it is measured, and a
  void that holds one is no longer refused as "not one convex cell". **The boundary.** The
  part still stops at it: the hidden bodies a cell holds are walls for the material and not
  for the ray. The plan trims the footprint at every hidden body's face on the axes the part
  takes — the largest rectangle of `Fit` and the ring of `Shape` — and the placement guard of
  X72 refuses anything that would still intersect one, so a shelf behind a hidden facade takes
  the depth the facade allows instead of sticking in it or crossing it. The awkward cases are
  decisions: a hidden body wholly inside the cell (the rectangle goes around it; a shape that
  cannot be drawn around it is refused with the niche's own sentence), a hidden part thinner
  than the board, a hidden facade that spans the whole opening (the part takes what is left,
  and a void with nothing left says so), and a hidden container whose children are visible
  (the subtree goes with it, as the frame already does).
  Done: With a frame's facades hidden the shelf fill measures the case's own void instead of
  the phantom planes and the ghost lands in the clear space, its depth stopping at the
  facade's inner face; a pointer's ray passes a hidden panel to reach the space behind it,
  while a part created or carried there stops at the hidden faces and never intersects them; a
  hidden body standing inside a void is a boundary of the part and never a slice of it, in
  both builds; the niche row, the distance fields, the picking and the drawing name the same
  parts in both states; showing a part again restores every reading and changes no document
  field; a hidden container hides its whole subtree for the tools as it does for the frame;
  cargo xtask ci is green.
  `files: crates/ui/src/view_flags.rs,crates/model/src/project/niche.rs,crates/model/src/project/move_query.rs,crates/model/src/project/surface.rs,crates/model/src/project/fill.rs,crates/ui/src/void.rs,app/src/document.rs,app/src/scene_build.rs` — `36a1cd4`

- `[x]` **X84** a cut is measured from where the piece stands
  Why: In the fourth session the block was carried past the bar and then pulled 1330 mm back
   across it when the pointer drifted 1 mm into the bar: every axis cut is resolved against the
   piece start box, though the piece has been carried since. The owner reads it as the block
   jumping left when it should have stood still.
  Shape: limits_from(from, proposed) resolves the same proposal from the place the piece was
   drawn last frame; limits(proposed) stays limits_from(ZERO) so the axis handle and every
   existing answer keep their meaning. The destination is still asked whole first; a retry pass
   may free an axis but never lose the face the drag rests on, and a sliver thinner than
   CONTACT_MM at a face is a touch, not an overlap.
  Done: A piece resting past a body stays at its face when the hand drifts into the body; the
   near side is still reachable when the destination is there; both directions along one body
   answer the same; the gate is green.
  `files: crates/model/src/project/move_query.rs, app/src/translate_gizmo.rs, docs/decisions/0173-a-cut-is-measured-from-where-the-piece-stands.md` — `21d94d2`

- `[x]` **X83** a crossing rests on the face
  Why: The owner pushes a horizontal block butt-first into a vertical one: it passes to the
   other side at once, though it should rest on the face and wait for the cursor to cross the
   body. The other direction freezes and jumps much later, so the two directions read
   differently. The hold compares the answer step with the hand step, and this session logged
   single frames of 500-1000 mm of pointer travel, so a leap across a whole body is read as
   ordinary travel and no frame shows the piece on the face.
  Shape: The rule names the body a straight carry passes through (crossing) and the body the
   hand itself stands inside (enclosing), both with the swept face test the drag already uses.
   The carry holds a granted place beyond such a body for JUMP_HOLD, whatever the hand did, and
   keeps the hold age at zero while the hand is still over the body: the wait is the cursor
   crossing the thickness, not a timer. A cut answer is the face already and is never held.
  Done: A place granted whole beyond a body is held on the face for JUMP_HOLD even when the
   pointer crossed the whole body in one frame; the hold keeps no age while the hand is over
   the body and takes the place the frame it comes out; both directions read the same; a cut
   answer and a typed number are never held; the gate is green.
  `files: app/src/translate_gizmo.rs, crates/model/src/project/move_query.rs, docs/decisions/0172-a-crossing-rests-on-the-face-before-it-is-taken.md` — `6af7d87`

- `[x]` **X82** the free slot is not refused by the staircase
  Why: The third logged session has the hand at (-171, 236) and the answer at (-94, 236), held
   while the pointer kept travelling, and its own blocked=none proves the destination was free.
   resolve walks the axes one at a time and never asks the placement they add up to, so a free
   slot in front of a standing body is refused whenever every single axis to it is blocked. The
   owner reports exactly that: a vertical part passes neither in front of nor behind a
   horizontal one, though the space is there.
  Shape: resolve asks the whole proposal first: if the piece may rest there, all three axes are
   taken and no contact is reported. Only a refused destination is walked axis by axis, as 0166
   decided, and the walk runs up to three passes so an axis cut on the first pass is asked
   again once the axes after it have moved the piece. The boxes of the log become a test: the
   slot in front, the slot behind, and the face when there is none.
  Done: The whole destination is asked before the axes and taken when free; a cut axis is
   re-asked after the other axes move; the reported board passes the standing body in front of
   it and behind it; in line with it, it still stops at its face; the gate is green.
  `files: crates/model/src/project/move_query.rs, docs/decisions/0171-the-place-the-hand-names-is-asked-before-the-axes.md` — `c6eb56a`

- `[x]` **X81** a report names the part that was in the way
  Why: The second logged session ends with a panel clamped at 466 mm while the hand asks for
   2000 and the line names only Id(3). The numbers prove a cut and say nothing about what cut
   it: a bare id, no kind, no box, and the take line names a bare Id(2) as well. The owner
   reads the same log and reports that the mechanism works wrongly; neither side can settle it
   while the obstacle is anonymous.
  Shape: The take line names the piece: its kind, its name, its world box and its axes. The
   carry line gains blocked=…, read from MoveRule::blocked_at — one function beside free_at, so
   the log cannot disagree with the drag — naming the first part the destination would rest
   inside, its kind and its box. The node itself is never printed, because it carries geometry.
  Done: A take line says kind, name, box and axes of the piece; every cut names the obstacle
   with its kind and world box; the log and the drag ask one predicate; the log line still
   carries no geometry, and the gate is green.
  `files: app/src/translate_gizmo.rs, crates/model/src/project/move_query.rs, docs/decisions/0170-a-report-names-the-part-that-was-in-the-way.md` — `6cb53d6`

- `[x]` **X80** what the log said: a typed zero, a lost bond and a stale hold
  Why: The owner ran the first logged session and said "плохо. проверь логи". The file answered
   it in three lines: a typed zero in the carry distance field pinned the piece where it
   started (0156 frames with asked far from delta and typed=Some(0.0)); the hand-to-pivot bond
   was lost on 135 frames and the plane branch never read it again, so the carry stood still;
   and the jump hold was skipped under a typed number, leaving a pending request that would
   fire on release. The file also carried 13 megabytes of winit tracing spans because the sink
   passed every crate at debug.
  Shape: A typed zero releases the face in Distances::place, as every other typed field of the
   editor already does (0092, 0126), so the pointer takes the face back instead of the part
   being pinned against the wall. The carry reads the hand-to-pivot offset again when it is
   missing, from the piece pivot and the hand. A typed number clears the pending jump. The sink
   passes another crate target only at a warning, and the carry line gains typed, held, offset
   and the hold age so the next report separates a rule cut from a pin from a hold.
  Done: A zero typed into a carried piece distance field gives the axis back to the hand and
   the piece follows again; a camera gesture or a pointer that leaves the work area no longer
   freezes the carry; a pending jump does not fire when a typed number is released; the log of
   a session is kilobytes of our own lines and no winit spans; every existing carry and
   distance test keeps its answer, and the gate is green.
  `files: crates/ui/src/distance.rs, app/src/translate_gizmo.rs, app/src/logging.rs, docs/decisions/0169-what-the-move-log-said.md` — `352e7da`

- `[x]` **X79** the shell logs the carry, and a jump is measured against the hand
  Why: The owner asks for a logging system that carries what a bug report needs: the moved
   object, its coordinate and the cursor's coordinate, so a gesture's behaviour can be read
   after the fact. The same message reports a regression of X78: the piece now jerks and jumps
   instead of travelling. The cause is that the jump hold compared the rule's answer with an
   absolute 15 mm step and the pointer's travel in points, so at a zoom where a few points mean
   a hundred millimetres every ordinary frame was read as a jump and the piece moved in held
   bursts.
  Shape: The shell installs one `log` sink before anything else: a level from `Z3L_LOG`, a file
   beside the workspace settings bounded at four megabytes, and the same lines on stderr. The
   carry writes the node, its world coordinate, the cursor in points and the hand's world
   point, the delta the hand asked for, the delta the rule resolved, the delta the carry
   settled on, the jump hold and the contact/capture per axis; the held drag writes its
   one-axis line; take, drop and cancel are info. The jump is measured against the hand's own
   travel instead of an absolute step, so ordinary motion is never held.
  Done: A run with `Z3L_LOG=debug` writes a line per carry frame with the object, its
   coordinate, the cursor and all three deltas, and `Z3L_LOG=trace` adds the rest; the file is
   bounded and appended across runs; a drag at any zoom follows the hand without held bursts,
   and only a crossing of an obstacle is still held for a sixth of a second; the gate is green.
  `files: app/src/logging.rs, app/src/main.rs, app/src/translate_gizmo.rs, README.md` — `a412412`

- `[x]` **X78** a jump is held for a moment, and the object move has its icon
  Why: Two reports from the owner on one screenshot of a room. A post carried up to a slab's
   underside flips above the slab instead of resting on its face, which is the destination rule
   (ADR 0166) crossing a solid in one frame as soon as a place beyond it fits; the owner asks
   for a pause or a tolerance. And the object move has no icon while the band that names it is
   text only, though the drawn drafts were approved.
  Shape: The carry holds a crossing for a sixth of a second: a delta that changes by more than
   a jump while the pointer barely moved keeps the previous place, and the same request
   accepted for 0.12 s takes it, so a hand that brushed a face never flips the piece over it. A
   face that already touches and is carried into is a stop at zero rather than a separation
   that never closes, which is what made a post touching a slab report no contact at all. The
   approved drawing becomes assets/icons/transform/object.svg on the 24 grid with the model and
   modify inks, a transform theme in the icon module, a row in assets/README.md, a glyph beside
   the object move's word in the status band, and the fallback to the word alone while the
   asset is a placeholder.
  Done: A post whose top touches a slab's underside stays on the face while the hand asks for a
   few millimetres into the slab, and only a continuing request carries it past; a jump is held
   for a sixth of a second and a fast hand takes it at once; the object move's band cell draws
   the cube and the arrow, the other three cells stay words, and the narrowest window still
   holds the band; every contact test keeps its answer where the face is already touched, and
   the gate is green.
  `files: app/src/translate_gizmo.rs, crates/model/src/project/move_query.rs, assets/icons/transform/object.svg, crates/ui/src/icons.rs, app/src/status_bar.rs` — `5f156d1`

- `[x]` **X77** the move answers the place the piece lands, not the path it crosses
  Why: Reported by the owner with screenshots of a room: two plain solids side by side stop at
   each other and cannot be carried into the empty place beyond, a post cannot be carried past
   a shelf although the shelf ends, and in perspective and axonometry solids and the carcass
   pass through one another. The cause is one: the drag's rule stops the piece at the first
   contact along the path it would travel from the start boxes, so a place beyond an obstacle
   is unreachable by construction, whatever the pointer names. The second cause is that a shell
   and a body are skipped entirely in a drag and in the write's guard, because a shelf in a
   case is a body in a shell, so a carcass and a solid body pass through one another. The third
   is that per-axis answers combine into a destination inside a turned neighbour, which is how
   a diagonal carry cuts a corner.
  Shape: The rule answers the place the drag lands and not the path it crosses: when the whole
   destination the hand names is free, the piece goes there, jumping past whatever stood
   between; when it is not, each axis is clamped at its first contact as today, so the piece
   rests against the face and slides along it. The destination is tested once for the whole
   vector, so a diagonal carry cannot cut a corner. A legitimate nesting — a piece in a case, a
   unit inside another — is legal and never a collision, while a shell and a body that are not
   nested stop each other like two bodies. The write's guard uses the same pair rule, so the
   drag and the release cannot disagree.
  Done: A solid body carried to a free place beyond another body lands there, while a carry
   into it stops at its face; a body and a carcass stop each other, and a shelf inside a case
   still moves freely within it; a diagonal carry whose per-axis limits would cut a corner is
   stopped; a panel jumps past a neighbouring panel into the free place beyond it; every
   existing contact test keeps its answer where the destination is blocked, and the gate is
   green.
  `files: crates/model/src/project/move_query.rs, crates/model/src/project/surface.rs, app/src/translate_gizmo.rs` — `fb7b34a`

- `[x]` **N27** the move tool is the object move, and a solid body stops at another body's faces
  Why: Owner's request: the move tool is not the furniture move but the object move, because a
   room is furnished with more than furniture. For a furniture piece nothing changes; a solid
   body is measured by its own faces, so a turned chair stops where its face touches the
   neighbouring body and not at the world box around it. Today the tool measures every contact
   by the world box, which is early by the slack a turned body carries, and it hands a
   selection that is not furniture no snapping at all, so a loose body cannot be put on the
   floor plane or on the millimetre grid. The object-type idea (wall, floor, ceiling, skirting,
   cornice) is the owner's next step and is not this entry.
  Shape: The rule keeps one reading of contact for a furniture piece and gains an exact one for
   a solid: a swept separating-axis test over the two boxes' own frames answers the first
   distance at which the two bodies touch along the world axis the drag runs on, so a contact
   is measured by faces and a contact that cuts the drag is rounded towards the start, which
   keeps the release from landing a placement the write would refuse. Every selection now gets
   the workspace's snapping; a face-measured mover takes the coordinate planes and the grid and
   not another part's world box, which is the coarse reading it no longer shares. The mode, its
   id, its key row and its words become Object, and the model's furniture_axes becomes
   move_axes because it answers any move. The furniture rules (a panel's thickness axis, a
   floor class's height) are untouched. An ADR records the split between the two readings and
   why.
  Done: A turned solid body dragged at a neighbour stops where its own face meets the
   neighbour, which is later than the world box would allow, and its contact is the same box
   the write refuses; a loose body drags onto the coordinate planes and the 1 mm grid and is
   not captured by another part's world box; every furniture test keeps its answer and its
   snapping; the mode reads Object in the band, the menu and the Settings page, and draws no
   icon yet; the gate is green and an ADR records the decision.
  `files: crates/model/src/project/move_query.rs, crates/model/src/project/surface.rs, crates/ui/src/transform.rs, crates/ui/src/inventory.rs, crates/text/src/messages.rs, app/src/gizmo_math.rs, app/src/translate_gizmo.rs, plan/map.md` — `8366029`

- `[x]` **X76** a carried frame leaves its grips behind, and a grip steals the press that puts it down
  Why: Observation, from the owner's screenshot of a carried frame: the frame moved and its
  fourteen grip rings — eight corners and six face centres — stayed at the place it was taken.
  The grips are read from the document (`BoxGrips::paint` calls `BoxBody::read(project,
  node)`) while the body itself follows the drag preview, so the overlay and the picture
  disagree for the whole gesture. The same defect has a second half: a press within the grip
  radius of a carried piece arms a grip resize instead of putting the piece down, because the
  shell's `gripping` test does not know a piece is in hand. Expected: a carried frame's grips
  ride with it as its corner brackets do, and a press while a piece is in hand is the click
  that puts it down.
  Shape: The grips read the drag preview the way the brackets and the renderer do: the body's
  world placement goes through `Preview::moved_world` before a grip is projected, so a
  translation carries the rings and a rotation turns them. The shell does not arm a grip while
  the furniture move holds a piece — the next press belongs to the carry.
  Done: The grips of a frame in hand sit on the previewed body in both tools, a translation and
  a rotation; a press over a carried piece's old grip position puts the piece down instead of
  resizing it; the envelope's sides are unchanged by that press; `cargo xtask ci` is green.
  `files: app/src/box_gizmo.rs,app/src/document.rs,app/src/frame_tests.rs` — `0d85cba`

- `[x]` **X75** a carried frame lags the hand and leaves its brackets behind
  Why: Observation, from the owner, on the furniture move of a product frame bound to the
   floor: the piece is sluggish — the hand runs away from it — and the corners of the open
   frame's box stay where the piece was taken. Reproduced headlessly: a floor frame carried 120
   points across the screen and 80 points up moves 113 and 21, so the piece gives up nearly
   four fifths of the hand's depth travel. Cause: a multi-axis carry meets the pointer on the
   camera's own plane through the pivot, and the rule then keeps only the horizontal part of a
   delta measured in a plane turned away from the floor (ADR 0163), so the piece follows a
   foreshortened copy of the hand. The brackets are collected from the frame the document still
   holds, so they do not follow a drag at all. Expected: the piece keeps the screen offset the
   click gave it, on the plane its class allows — exactly under the hand across the floor — and
   every mark of the carried level, its corner brackets included, travels with it.
  Shape: The carry meets the pointer on the plane the piece may travel in: the plane across the
   one axis its class forbids (the floor, for a floor-bound frame), the camera's own plane only
   when its three axes are free, and the hand-travel latch for a one-axis panel. The brackets
   read the drag's preview instead of the placements the document still holds.
  Done: A floor frame carried by the hand keeps it, its screen travel equal to the pointer's on
   both screen directions; the same frame given a wall class still follows the hand in depth; a
   one-axis panel keeps its latch, its fields and a typed gap; the brackets of an open product
   or group stay on the carried level while the piece is in hand and go back with it; one carry
   is still one undo entry; ADR 0163 is amended and the map rows are current; cargo xtask ci is
   green.
  `files: app/src/translate_gizmo.rs,app/src/gizmo_math.rs,app/src/open_frame.rs,app/src/document.rs,app/src/frame_tests.rs,docs/decisions` — `c718acb`

- `[x]` **X74** the furniture move carries a frame on every axis its class allows and slides it along the face it meets
  Why: The owner, using the furniture move on a product frame: it travels one axis at a time,
   so a floor cabinet cannot be moved across the floor in one gesture and a wall cabinet cannot
   be moved in the plane it hangs on. The mount trait therefore reads as if it changed nothing,
   because both a floor and a wall piece still obey the one axis the hand named (ADR 0151,
   0153). The frame must move on every axis its class allows — a floor piece across the floor
   plane, a wall piece everywhere — and a face it meets must stop that axis while the other
   axes keep carrying it.
  Shape: The furniture carry stops latching one axis for a piece that allows more than one. The
   pointer is taken on the camera plane through the pivot at the take, so the hand proposes a
   world vector; the rule answers it axis by axis, which zeroes a forbidden axis (a floor
   piece's height, a panel's in-plane directions), snaps each allowed axis to a surface and
   cuts each at its first contact, so a blocked axis stops and the free ones slide. A one-axis
   piece keeps the hand-travel latch, its exact-distance fields and its typed gap; a multi-axis
   delta keeps the fields on its dominant allowed axis, so a typed number still pins one face.
   The class is read where the rule is read, so changing it in the properties card changes the
   carry at the next take, and a test proves the same node changes behaviour.
  Done: A floor frame carried diagonally changes X and Y in one gesture and keeps Z; the same
   frame given a wall class moves in Z as well; a frame dragged into a neighbour stops on that
   axis and still slides on the free one; a panel still offers its thickness axis only and its
   typed gap still lands; one carry is one undo entry; an ADR and the map rows are updated;
   cargo xtask ci is green.
  `files: app/src/translate_gizmo.rs,app/src/gizmo_math.rs,crates/model/src/project/move_query.rs,app/src/document.rs,app/src/frame_tests.rs,docs/decisions` — `cea450f`

- `[x]` **X72** a moved part may come to rest inside another part
  Why: Observation, from the owner: moving a panel, it sinks into an existing panel, and a part
   may not come to rest inside another part. Reproduced paths around the rule, not inside it:
   the rule itself does stop a body at a body (`stop_at_contact` and `blocking` in
   `move_query.rs`), but it lives in the two gestures and nowhere else. The free `Move` applies
   no rule at all — ADR 0147 took the furniture rule out of it on purpose and X65's `Done` asks
   that "the free move still crosses it" — and `Project::move_rule` answers `None` for a panel
   that is not inside a product (`is_furniture`), so the furniture tool also carries a loose
   board through anything. Nothing checks the placement a command is asked to write, so a typed
   distance, a palette command or the assistant can land a board inside another one as well.
   The live path the owner used is not yet identified; the two open ends are the free move and
   a panel outside a product.
  Shape: The overlap is refused where the document is written, not only where a gesture runs.
  The contact test leaves `MoveRule` for one function both callers share (`move_query.rs`,
  with `SurfaceBox` from `surface.rs`): does the moved box come to rest inside a body or a
  shell that stays behind — touching faces are contact, not overlap, and a panel inside its
  own frame's envelope stays legal. **Hidden parts are read like visible ones**: the owner's
  rule is that a switched-off part is invisible to the eye and to the pointer, never to the
  material (X73), so the guard asks the document, not the sight. The placement commands
  (`node.placement.set`, `set_many`, the fill's `panel.create`) ask it and refuse with a
  sentence naming the part that is in the way; the gestures read the same answer first, so a
  piece stops at a neighbour instead of reaching a refusal, and the free move stops too —
  X65's crossing clause is narrowed by a new ADR, and the class rules, the axes and the
  snapping are untouched. A part that already overlaps another (a file written before this
  rule) can still be dragged out of the overlap: the test refuses a placement that makes an
  overlap worse, never one that makes it no worse. The awkward cases are decisions, not
  accidents: a selection of several parts against one neighbour, a shell inside a shell (a
  piece inside a case), a board that only touches, and a part carried with the camera moving.
  Done: A panel dragged into another panel stops at its face with both moves; a
   `node.placement.set` asked for the same overlap is refused with a sentence naming the part
   and writes nothing, so the revision does not move; a part already overlapping another can be
   dragged out of it and a touch is never a refusal; a piece inside a case's envelope and a
   selection of several parts are unchanged; the ADR is written, `docs/decisions/README.md`
   lists it and X65's clause is amended; cargo xtask ci is green.
  `files: app/src/translate_gizmo.rs,crates/model/src/project/move_query.rs,crates/model/src/project/surface.rs,crates/engine/src/node_cmds.rs,crates/engine/src/panel_cmds/panel.rs,app/src/frame_tests.rs` — `f9209e6`

- `[x]` **N26** a carried piece measures its gaps with arrows in the scene, not with a card at the hand
  Why: The carried piece's gaps are numbers in a floating card that follows the hand, and the
  owner wants them in the scene: a yellow dimension arrow from each face of the piece to the
  nearest object, with the editable gap in the middle of the arrow (reference picture:
  Screenshot from 2026-11-18 20-58-47.png in the owner's Pictures/Screenshots). The card also
  lags while a number is typed, drifts away from the pieces it measures after a camera gesture
  and covers the pointer (X66, X69).
  Shape: The two gaps of a carried piece are drawn where they are measured: an arrow per side,
  from the piece's face along the free axis to the surface the model probe answered (the
  neighbour face or the frame envelope), in the assistant line's own ink, with an arrowhead at
  each end and the gap's own field sitting in the middle of the run. The field keeps the
  behaviour the card's rows have today: a fresh gesture focuses the nearest one, Tab walks to
  the other, Enter locks the face, Escape gives the piece back to the pointer; a number pins
  the face and the opposite face follows. The floating card stops being drawn for the
  furniture move; the inspector still shows the same two rows from the same Distances (ADR
  0119), and a box, a pull or a niche keeps its own card. The arrows are clipped to the work
  area, thin and dim while the pointer is elsewhere, and are never drawn for a panel whose
  axis points at the camera. Dimension grammar comes from the drafting skill.
  Done: A carried piece draws two arrows with a field in the middle of each; typing, Tab, Enter
  and Escape behave as the rows do today; the furniture move draws no card; the inspector
  still measures the same numbers; the arrow is not drawn for a view-aligned axis; a frame
  test drives a gap through the arrow's field and asserts one command and one undo entry.
  `files: crates/ui/src/distance.rs,crates/ui/src/tool_card.rs,app/src/document.rs,app/src/gizmo_math.rs` — `4870510`

- `[x]` **N20** the card says the position its class gives, and never asks
  Why: The owner asked the card for a position, then settled it: the class already dictates how
   the piece moves (mount: Floor | Wall, ADR 0097), so a product field would be the second
   source of truth that record refuses. What is missing is only the sentence: the card names a
   class code and says nothing about whether the piece stands or hangs, so a maker cannot tell
   why a floor cabinet will not rise or why a wall cabinet does. No field and no filter: the
   card reads the trait.
  Shape: One row under the class: the position the chosen class carries, said in words (On the
   floor / On the wall), dim, and absent when the class has no mount rather than guessed. The
   class list is not filtered and the class stays the only stored fact. A height above the
   floor stays the makers placement, as ADR 0100 has it, so the row describes the rule and
   never sets a height. Two messages carry the words in both languages.
  Done: A headless test opens the card on the placeholder and reads On the floor, chooses the
   wall cabinet and reads On the wall; a class without a mount draws no position row; cargo
   xtask ci is green.
  `files: crates/ui/src/product_card.rs,crates/model/src/class.rs,crates/text/src/messages.rs` — `2cb817d`

- `[x]` **O7** a package travels between workshops
  Why: A workshop extends its directory and hands the extension to another workshop.
  Shape: Package export and import as a folder, connect and disconnect, requires on registry
   revisions, a refusal on a duplicated id.
  Done: A package exports from one directory and imports into a second unchanged, and an id
   clash is refused with both packages named.
  `files: crates/catalog/src/source.rs,crates/project/src/lib.rs` — `b2a651b`

- `[x]` **N19** the frame is drawn by the box tool it inherits from the cuboid, not by a card beside it
  Why: The owner: the frame kept the old card where the box has a typed height field, and the
   base tool should be one tool shared by both. Today the frame draws through BoxDraft, which
   labels its two base sides but takes no typed number, while the cuboid draws the sketch
   rectangle with the sketch field plates and pulls on Z; and the frame pull shows a titled
   pane with a check and a cancel where the cuboid shows the lettered H plate. Two gestures
   that build one document read as two tools.
  Shape: The frame drawn method arms the same rectangle tool the cuboid cell arms, differing
   only in the owner of the commit (product.create against object.primitive.create) and in the
   extras the tool card offers while the draft lives (the class, and later the footprint and
   the position). The base plates, the height pull and its lettered H plate, Enter, Esc and the
   one undo entry are the shared ones; BoxDraft keeps only what the envelope grips still read
   from it, or retires with box_tool.rs.
  Done: The frame cell and the cuboid cell draw the same base plates and the same H plate,
   compared row for row in a headless test; Esc drops the frame draft with no history entry;
   one undo takes the created frame; cargo xtask ci is green.
  `files: crates/ui/src/editor/creation.rs,crates/ui/src/box_tool.rs,app/src/document.rs,app/src/box_gizmo.rs,app/src/extrude_gizmo.rs` — `91063ac`

- `[x]` **O6** the directory application edits a package
  Why: A directory nobody can edit is a file format.
  Shape: A second binary on the same stack: item tree, card, property editor, kind registry
   view; one writer behind the lock, atomic writes, revision bumped last.
  Done: A new item with properties is authored, saved and read back by the editor on a new
   revision.
  `files: crates/catalog/src/source.rs,crates/catalog/src/wire.rs,app/src/cli.rs,app/Cargo.toml` — `bcd0aa1`

- `[x]` **N17** the frame says its footprint: a cut corner or a closed contour, and a height
  Why: The owner asks for a frame whose reserved space is not a box: a corner kitchen cabinet
   with one 45-degree cut, an end table with a 120-degree cut, and a frame drawn from a closed
   contour. Today an envelope is three lengths, and ADR 0097 says in so many words that a
   sloped or reshaped one is a new field and a new decision, so neither the card nor the
   gesture can offer a shape before that decision is recorded.
  Shape: The envelope gains a footprint beside the height: the rectangle it is today, a
   rectangle with a cut at one or more corners, or a ring drawn on the plane, which is always a
   reserved space and never a body. A cut stores offsets, not an angle: the offset along each
   edge is what a maker measures on a board, and it reuses the panel corner language,
   CornerFeatureKind (a chamfer of two setbacks), so one corner rule serves both. The corner
   type is chosen first and names the row that follows: a chamfer offers its two offsets, a
   fillet offers a radius only after the type is chosen. x and y stay the footprint bounds so
   the readers, the export and the containment diagnostic keep an answer; the scene draws the
   wireframe from the footprint, picking and the grips read it. An ADR records the footprint
   and the corner rule (offsets for a chamfer, a radius for a fillet, the type first).
  Done: A frame with a 45-degree and a frame with a 120-degree cut round-trip through the file
   as their offsets, draw as the cut outline and are picked inside it; a fillet radius is
   offered only after the corner type is chosen; a contour frame stores its ring as a reserved
   space and pulls its height; a cut that eats an edge is a readable refusal; the ADR is
   written and docs/decisions/README.md lists it; cargo xtask ci is green.
  `files: crates/model/src/container.rs,crates/scene/src/lib.rs,app/src/scene_build.rs,app/src/box_gizmo.rs,crates/ui/src/product_card.rs` — `85cf0b2`

- `[x]` **O5** the editor hot-reloads the directory
  Why: The directory is edited elsewhere; the editor must apply a new revision without a
   restart.
  Shape: A revision watched off the frame path, a snapshot swapped whole at a frame boundary,
   derived data recomputed and the undo history untouched.
  Done: A changed fixture re-derives a panel's thickness and appearance live, and the undo
   stack is intact.
  `files: app/src/main.rs,crates/engine/src/session.rs,crates/engine/src/lib.rs` — `b0d1c49`

- `[x]` **O1** the default catalogue carries a 4 mm back sheet, so an applied or a grooved back resolves
  Why: Every back type but the inset one needs a 4 mm sheet, and the default catalogue has no
   such row, so the back falls back to a number written in code, which is the one thing the
   material rules forbid.
  Shape: A row in the default catalogue carrying the thickness, the sheet stock and the edge
   rule; the back type's planes read it, and an out-of-range material stays a refusal.
  Done: A test builds an applied back and finds its thickness in the catalogue, and the inset
   type still uses the 18 mm stock.
  `files: app/src/scene_build.rs,crates/catalog/src/starter.rs` — `b0d1c49`

- `[x]` **O4** the directory crate holds the item envelope, the registries and the index
  Why: The directory needs one item envelope, typed registries and an index before anything can
   read it.
  Shape: ItemId, kind and trait registry, property registry with typed values, families, an
   index and the DirectorySource port; the mock, MaterialId and the old loader are deleted in
   this change.
  Done: A fixture package of every starter kind loads, a bad row is refused with its package
   named, and the mock file is gone.
  `files: crates/catalog/src/lib.rs,crates/catalog/src/catalogue.rs,crates/model/src/ids.rs,app/src/scene_build.rs` — `b0d1c49`

- `[x]` **N23** the empty-space ghost passes the neighbour it meets and holds at the frame envelope
  Why: The owner, confirmed: a panel created in a frame runs into its neighbour and freezes
   there, and should instead stop at it and jump past it into the free space beyond when the
   pointer crosses; and a panel dragged in an empty frame or an empty part of one should stop
   at the frame envelope and not vanish when the pointer leaves it. Today the fill plan clamps
   the free-axis position inside the void and refuses a point outside the open product, so the
   ghost sticks at the panel it meets and disappears at the envelope.
  Shape: The point under the pointer names the cell, the ghost fits that cell, and crossing a
   part re-plans into the cell beyond instead of clamping at the part; a point outside the
   product clamps to the envelope inner face, so the ghost stays the last part it could place
   and the click creates what was drawn. A refusal that is not about the pointer (a void
   thinner than the board, a cell that is not convex, another product void) still says why. The
   ghost stays the one measurement the click stores, so the picture, the numbers and the
   panel.create cannot disagree.
  Done: A shelf ghost at a panel face jumps into the cell above it when the pointer crosses the
   panel; a pointer beyond the envelope keeps the last ghost and the click creates that part; a
   void thinner than the board still refuses with its sentence; one click is one undo entry;
   cargo xtask ci is green.
  `files: crates/model/src/project/fill.rs,crates/model/src/project/niche.rs,app/src/fill_gizmo.rs,app/src/document.rs,crates/ui/src/void.rs` — `0bede29`

- `[x]` **X71** the carry's hand is the pointer the viewport hit-tests while it is displaced
  `files: app/src/document.rs,app/src/translate_gizmo.rs,app/src/frame_tests.rs` — `0fc31df`

- `[x]` **X70** the carry's hand is the drawn pointer, not the system one
  `files: app/src/translate_gizmo.rs,app/src/document.rs,app/src/main.rs,app/src/work_cursor.rs` — `58c2988`

- `[x]` **X69** the camera gesture hides the pointer and returns it to the middle of the piece
  `files: app/src/document.rs,app/src/translate_gizmo.rs,app/src/frame_tests.rs` — `3de9d3f`

- `[x]` **X68** a camera change keeps the piece and returns the pointer to it
  `files: app/src/translate_gizmo.rs,app/src/document.rs,app/src/frame_tests.rs,crates/scene/src/camera.rs` — `58324e5`

- `[x]` **X67** a camera change leaves the carried piece in the hand
  `files: app/src/translate_gizmo.rs,app/src/gizmo_math.rs,app/src/document.rs,app/src/view_layout.rs,crates/scene/src/camera.rs` — `bac9750`

- `[x]` **X65** a carried piece runs away from the cursor when the hand strays off its axis
  Why: Observation: a board carried by the furniture move runs away from the cursor —
   reproduced in the divider fixture, where a pointer that moved sideways and up carried the
   board from a 50 mm contact to -715 mm. Expectation: a carried piece follows the hand, and a
   hand that moves across the piece's axis moves it none. Suspected cause, reproduced: the
   distance is the projection of the pointer's ray onto the axis line, and that projection is
   unstable as soon as the pointer strays sideways from the line — 69 mm of travel for a purely
   sideways 200 pt move in the default view, hundreds once the axis is oblique to the view.
  Shape: Measure the carry by the hand's own travel: the pointer's movement projected onto the
   axis' screen direction, scaled where the piece was anchored (the local slope of the
   projection, one point along that direction). The anchor is set when the axis is named and on
   every frame that drives the camera, and nowhere else, so the piece cannot move when the view
   does and cannot run away from the hand. The held handle keeps the ray's projection, because
   a handle sits on the line.
  Done: A pointer that moves across the axis' screen direction changes no distance, at any
   distance from the line; a pointer that moves along it carries the piece at the scale the
   projection gives at the take; an axis that points at the camera carries nothing; the rule,
   the fields and the capture are unchanged; the divider stops at its neighbour and the free
   move crosses it (amended by X72, ADR 0162: the free move stops at the neighbour too, and the
   clause is the one X72's `Done` carries).
  `files: app/src/translate_gizmo.rs,app/src/gizmo_math.rs,app/src/frame_tests.rs` — `824859f`

- `[x]` **X66** the carried piece's distance plates take the hand that carries it
  Why: Observation: the gap plates of a carried piece take the hand. The card is anchored at
   the pointer, so the plates sit where the hand is; a press on one does not put the piece
   down, it starts the plate's scrub, which pins the number the drag passes through — the piece
   then jumps to that gap and stops following the pointer, exactly as the owner's two
   screenshots show. Expectation: while a piece is carried nothing between the hand and the
   scene may take the pointer, because the press that ends a carry is the drop. Suspected
   cause: `crates/ui/src/tool_card.rs` draws an interactive `egui::Area`, and the scrub of an
   unfocused row commits live, so the plate's number is pinned by the drag.
  Shape: The tool card of a carried piece is drawn without pointer interaction: it keeps the
   keyboard (the field nearest the pointer still takes it, and typing a gap still pins) and
   loses every pointer sense, so a press anywhere over it reaches the viewport and puts the
   piece down. The card of every other gesture keeps its pointer, because those gestures have a
   button in the hand and the plate is a deliberate target.
  Done: A press over the carried piece's card puts the piece down and commits one placement; a
   press-and-drag over the card scrubs nothing and pins nothing; typing a gap on that card
   still pins the piece; the fill, box, extrude and sketch plates stay interactive; frame tests
   and cargo xtask ci are green.
  `files: crates/ui/src/tool_card.rs,crates/ui/src/distance.rs,app/src/document.rs,app/src/frame_tests.rs` — `824859f`

- `[x]` **N25** a piece in hand blocks nothing, and the view may move under it
  Why: The owner, using N24: a piece in hand freezes the viewport. Orbit, pan and the wheel are
   refused while the furniture move carries a piece, so a maker who took a shelf cannot turn
   the case to see where it goes — the one thing the gesture needs. The hold owns no button, so
   nothing about it justifies owning the view.
  Shape: The carried piece blocks nothing. The camera keeps orbiting, panning and zooming under
   it, and when the view moves the hold re-anchors instead of dragging the piece along: the
   piece keeps the distance it has and the hand continues from the pointer's new place. A tool
   that takes the pointer — a draft, a pull, a grip, the ruler, the niche — or a command that
   lands under the hand (undo, delete, a rename) ends the hold and puts the piece back, because
   the hold is not a mode. A held handle drag keeps freezing the camera, because the button
   under the hand is the drag.
  Done: The camera orbits, pans and zooms while a piece is in hand, and the piece keeps its
   distance through all three; the next click commits exactly the distance the pointer added
   after the view moved; a running tool or a command under the hand puts the piece back and
   writes nothing; a held handle drag is unchanged; frame tests and cargo xtask ci are green.
  `files: app/src/translate_gizmo.rs,app/src/document.rs,docs/decisions` — `fb6bbc0`

- `[x]` **N24** the furniture move takes the piece by a click and follows the pointer
  Why: The owner, after using the furniture move: the axis handles are the wrong affordance for
   it. A maker takes a board by its body, not by a three-point arrow, and holding the button
   through a 900 mm slide is the long part of the gesture. The tool should take the piece by
   any part of it, follow the pointer with the hand free, and put it down on a click.
  Shape: The furniture move draws no handle. A click on a movable body selects it and takes it
   in hand; from then on the pointer moves it through the document's rule (contact, snapping,
   the panel axis) with no button held, and the next click drops it as one
   node.placement.set_many. Escape puts it back, changing the mode does the same, and the
   camera stays put while a piece is in hand. The axis is the one allowed axis nearest the
   hand's travel, latched at the first movement, so a panel still only slides along its
   thickness; the exact-distance fields stay, because a latched axis is a number as before. The
   free Move keeps its arrows and its held drag.
  Done: A click on a panel in Furniture mode takes it and the pointer moves it with no button
   held; a second click commits exactly one revision and one undo entry; Escape restores the
   placement and writes nothing; a click that never moved writes nothing; a body that may
   travel nowhere is not taken; a locked piece is not taken; the handles are not drawn and no
   axis is offered in that mode; the panel still moves only along its thickness; the fields
   still type a distance; the frame tests and cargo xtask ci are green.
  `files: app/src/translate_gizmo.rs,app/src/document.rs,app/src/status_bar.rs,crates/text/src/messages.rs,docs/decisions` — `e0e7a37`

- `[x]` **O3** the directory is decided: three records, the domain documents and the task seeds
  Why: The catalogue outgrew two typed tables; the directory replaces it and every later task
   reads this decision.
  Shape: 0148, 0149 and 0150 plus the rewritten domain documents and a pointer where
   materials.md was.
  Done: The three records are accepted, the two domain documents state the directory, and the
   task seeds exist.
  `files: docs/domain/nomenclature.md,docs/domain/technology.md,docs/decisions/README.md` — `9fec8f9`

- `[x]` **U113** select, move and rotate answer keys, and the status bar prints them
  Why: The owner asks for keys on the move and rotate tools. The three transform modes are one
   band in the status bar and have no row in KEYS, so the Settings page cannot list them and a
   maker reaches for the mouse for the most repeated action in the editor. The one key table
   already exists (ADR 0117); the modes are simply absent from it.
  Shape: A binding for Select, Move, Rotate and the furniture mode in inventory KEYS on chords
   no drawing tool owns: W, E and Q beside Shift+W for the furniture move, with R, M, A, C, N,
   L, P, V, G, S, O and F already taken by the sketch, the view and the niche. The status bar
   band carries four states and prints the key beside each label; the node context menu of the
   tree and the viewport offers the four as session entries in the list node_actions already
   keeps beside its command rows, because they are view state and write no document, so the
   action has a place in the menu without inventing a command for it. The Settings page lists
   the same four rows with the rest. This task waits for N22 to exist before it names the
   fourth mode; the other three can land first.
  Done: Each of the four modes answers its key from the shell and the status bar cell shows it;
   the tree row menu and the viewport menu both offer the four; the Settings shortcut list
   holds all four; the table test proves no two rows share a key and every binding prints in
   both languages; cargo xtask ci is green.
  `files: crates/ui/src/inventory.rs,crates/ui/src/node_actions.rs,app/src/shortcuts.rs,app/src/status_bar.rs,app/src/main.rs,crates/text/src/messages.rs` — `ff5f72c`

- `[x]` **N22** the furniture move is a tool of its own, and the free move keeps its hands off the rules
  Why: The owner wants two tools: the move the editor has stays free and turns the furniture
   snapping off, and a furniture move moves the object by its own rules — a panel only along
   its own Z, parallel to its AB planes, and a frame on all three axes but seeing its
   neighbours and the walls — with the distance to the neighbour or the wall as a typed field.
   Today one Move mode decides under the hand: the translate gizmo reads Project::move_rule and
   applies it whenever the selection is furniture (ADR 0102, 0103), so the same handle is free
   for a loose body and ruled for a cabinet, and no rule gives a panel its own axis at all.
  Shape: A fourth transform mode beside Select, Move and Rotate: Furniture. It is view state,
   never a document field (ADR 0113). The free Move drops the furniture rule and its snapping
   and keeps the exact micrometre drag; the exact-distance fields stay in both modes, because
   they are the typed path (ADR 0103) and the owner answer named the snapping alone. The
   furniture mode reads Project::move_rule and adds the panel rule: a panel moves only along
   its own local Z, the thickness axis, so it slides parallel to its AB planes and keeps them
   parallel; a shelf rises and falls in its thickness direction, a divider crosses the case, a
   back moves front and back. A frame moves on the three world axes subject to its class mount
   (a floor piece keeps its height), and every drag sees the neighbours, the planes and the
   walls of N21 through the distance fields of this mode, whose number is the gap to the face
   that stops it. One undo entry per drag either way; an ADR records the mode, the panel axis
   and what the free move no longer does.
  Done: A selected shelf moves only along its own Z and the two in-plane directions are
   refused; a divider moves across the case and a back moves in and out; a frame moves on three
   axes, a floor frame keeps its height and a neighbour stops it; the free move keeps a 97.4 mm
   drag where the furniture move stops at the wall, and the free move does not snap; a typed
   gap lands the face where typed and the field shows the same number; each drag is one undo
   entry; the ADR is written and docs/decisions/README.md lists it; cargo xtask ci is green.
  `files: app/src/main.rs,app/src/gizmo_math.rs,app/src/translate_gizmo.rs,app/src/status_bar.rs,app/src/document.rs,app/src/frame_tests.rs,crates/model/src/project/move_query.rs,crates/text/src/messages.rs,crates/ui/src/distance.rs` — `cd44446`

- `[x]` **N21** snapping is a setting: the coordinate planes, the frames and the tolerance
  Why: The owner: frames stick to each other, and the tolerance is the distance at which a
   piece jumps to another, like a snap; frames stick to the floor and to walls, and until a
   house-wall tool exists the virtual coordinate planes stand in for walls. Today the capture
   is two constants in move_query.rs (a 5 mm snap radius and a 1 mm grid), no coordinate plane
   is a candidate, and the maker cannot turn any of it off. Snapping is a taste and a workshop
   standard, not a code literal, so it belongs in the workspace settings like the grid step and
   the gizmo handle.
  Shape: One Settings section for snapping (in the View page, beside the grid): the coordinate
   planes on or off, the frames on or off, and the tolerance in millimetres that captures a
   drag and makes the piece jump — it lands flush, because the tolerance is the distance at
   which the snap fires and not a gap to keep. The move rule reads a SnapSettings value the
   shell passes in instead of the constants; the candidates gain the X=0, Y=0 and Z=0 planes
   (the floor included) beside the envelopes, the virtual faces and the part faces, and a
   capture still lands the faces together. A captured face draws a line on the plane or the
   neighbour and its field says the number, so a snap nobody can see is not a drag that feels
   broken. One ADR records the settings, the planes as stand-in walls and the tolerance
   reading.
  Done: A workspace file round-trips planes, frames and tolerance; a frame dragged within the
   tolerance of Y=0 jumps onto the plane and one dragged past it does not; two frames within
   the tolerance meet flush and beyond it stay apart; turning the planes off leaves the piece
   where the pointer put it; the field at the captured face shows the same number the rule
   used; the ADR is written and docs/decisions/README.md lists it; cargo xtask ci is green.
  `files: crates/model/src/project/move_query.rs,crates/ui/src/settings.rs,app/src/document.rs,app/src/translate_gizmo.rs,app/src/settings_store.rs,crates/text/src/messages.rs` — `5499a93`

- `[x]` **U112** the product card aligns its numbers and folds its class list
  Why: The card is the numeric path into `product.create` and it is about to grow fields
   (shape, position, corners), so its layout is read before it grows. Today each row label is
   as wide as its word, so the three number boxes start at three different x positions; the
   class list is a flat scroll of seventeen rows with no fold, so a maker hunting a wall
   cabinet reads the whole registry; and the paragraph under the title explains a rule the
   maker learns from the frame itself and cannot act on.
  Shape: A fixed label column (LABEL_WIDTH, at least one tree indent) with the shared scrub
   field beside it, so Width, Depth and Height start on one x. The class list becomes the
   registry tree the picker already builds: a foldable family caption, a foldable type row that
   is itself selectable, and its variant rows under it, drawn with egui CollapsingState like
   the scene tree; the type that holds the current class opens by default and a search opens
   every group it keeps. `class_picker::product_rows` returns that tree instead of a flat list
   of depths. The ProductCardHint message is deleted from the table in both languages.
  Done: A headless test draws the card and finds the three fields labels and numbers on one
   column; a closed type lists no variant and the type of the chosen class lists them; the hint
   is gone from both languages; cargo xtask ci is green.
  `files: crates/ui/src/product_card.rs,crates/ui/src/class_picker.rs,crates/text/src/messages.rs` — `b2f83b7`

- `[x]` **T10** the group digits follow the order of the work, so the case is 10 and the seat is 80
  Why: T9 made the picker sort the families by a presentation constant, which leaves the stored
   digits in the old order: a saved node still says 30.01 for a cabinet and 10.01 for a chair,
   and every export, report and reader still meets the seating first. The order belongs in the
   number, as the owner asked: the case starts at 10 and the seat ends at 80. No build has
   shipped, so a code may still move (ADR 0094 immortalises a code only once it ships).
  Shape: Remap the group digit of every class, host prefix, constant, doc table and test
   literal: 30 to 10 storage, 70 to 20 boards and trim, 40 to 30 surfaces, 20 to 40 lying, 80
   to 70 general, 10 to 80 seating; 50 and 60 keep their numbers. The type and variant digits
   stay, so 30.01.02 becomes 10.01.02 and the old 10.01 cabinet of furntypes.md is true again.
   presentation_rank and PRESENTATION_ORDER leave model, the picker and the product card walk
   registry() again, and docs/domain/classes.md section 7 lists the families ascending, which
   is now the order of the work. One ADR records that the digits follow the work and that group
   10 names storage, not the product role of 0097.
  Done: The cabinet is 10.01 and the chair is 80.01, the picker's first family is 10 and its
   last is 80 with no sort in the way, and a test proves every stored code resolves to the row
   the document gives it.
  `files: crates/model/src/class.rs,docs/domain/classes.md,crates/ui/src/class_picker.rs` — `f0f8f68`

- `[x]` **T9** the class list follows what a shop builds, not the order of the digits
  Why: A person meets the chair and the stool first, because the registry is ordered by family
   code, and the case a cabinet shop actually builds sits third while the placeholder product
   sits last. The picker's tree and the product card's list are both drawn in that order, so
   the first row of a new product is a scene prop.
  Shape: A presentation order in model: a constant list of family codes and presentation_rank
   by family, read by the class picker's tree and the product card's list; the table stays
   ascending by code because ClassCode::row binary-searches it. The order is 80 general, 30
   storage, 70 boards and trim, 40 surfaces, 20 lying, 50 fittings, 60 appliances, 10 seating.
   docs/domain/classes.md section 7 lists the heading paragraph in that order, and the existing
   family test compares the sequence instead of only the count.
  Done: The picker's first family is 80 and seating is last, the product card's first row is
   the placeholder and its last row is a seating class, and a family left out of the order
   fails a test.
  `files: crates/model/src/class.rs,crates/ui/src/class_picker.rs,docs/domain/classes.md` — `7322b60`

- `[x]` **U111** the drawing's words are fixed: a spacing is the clear opening, left is +X, and the depth includes the fronts
  Why: Three conventions decide every wardrobe dimension, and one of them was read backwards:
   340 and 320 were taken as axis spacing instead of clear openings, so the shelves landed on
   the wrong side. The code has no single place that says which side Left is, so a reader
   infers it from a mirrored picture.
  Shape: A Side helper with Left, Right, Front and Back and their axes, tied by a test to
   OpeningView::Left.direction(); a glossary paragraph in docs/domain/products.md fixing that a
   spacing is a clear opening, that depth is measured with the fronts, and that left is +X seen
   from the front.
  Done: A test asserts that Side::Left equals OpeningView::Left.direction(), the glossary
   states the three conventions, and cargo test -p model -p ui is green.
  `files: crates/ui/src/display.rs,crates/model/src/,docs/domain/products.md` — `17aee02`

- `[x]` **U109** the floor can be made see-through, and its shadow survives it
  Why: Owner, 2026-11-17: the floor should be see-through with a setting of its own, and the
   shadow must not suffer for it. U108 already made the plate write no depth, so a part under
   the floor is drawn over it; what is still missing is the *tint*: the plate is opaque, so
   below the floor you see the part instead of the part through the floor. The plate is drawn
   first in the view pass today (ADR 0142 keeps it there so the shadow costs no pass of its
   own), so blending it over what stands under it is an order change, not a colour change.
  Shape: A workspace value beside the other display strengths:
   `ViewportSettings::floor_opacity` in whole percent, sanitized, reset by *Reset display* and
   round-tripped by the settings test, with its MIN/MAX and one `Message` in both languages. It
   reaches the frame as frame data (`SceneFrame::floor_opacity`, read at draw time) and the
   renderer writes it into the per-view camera uniform the plate already reads — one more `f32`
   slot, because `shadow_plane` is full — so a drag costs no upload. The plate moves after the
   opaque and translucent bodies and before the edges, with `ALPHA_BLENDING` and still no depth
   write (U108), so it tints what stands under it and never hides it; the grid keeps the order
   U108 gave it. The shadow keeps its strength: the fragment mixes the mask into the plate's
   colour and the plate's alpha is `max(floor_opacity, cover * shadow_strength)`, so a shadowed
   patch of floor stays as dark as it was at 100 % and a transparent floor cannot erase its own
   shadow. At 0 % the plate and its shadow are gone, because a shadow needs a surface to darken
   — the field's hint says so. An ADR is required: it changes two consequences of ADR 0142 (the
   plate's place in the pass and an opaque plate), and it records the `max()` rule and why the
   shadow is not a separate blended layer.
  Done: At 100 % the floor looks exactly as it does today; at 40 % a shelf standing at -500 mm
   is seen through the floor's tint and the shadow beside it is as dark as at 100 %; a change
   of the value re-uploads nothing; the value survives a restart and Reset display restores it;
   a shot pair at 100 % and 40 % with a part under the floor and a shadow on it; the ADR is
   written and docs/decisions/README.md lists it; cargo xtask ci is green.
  `files: crates/render/src/ground.rs,crates/render/src/pipelines.rs,crates/render/src/scene.wgsl,crates/render/src/lib.rs,crates/scene/src/lib.rs,crates/ui/src/settings.rs,crates/text/src/messages.rs,app/src/document.rs,app/src/ui_shots.rs` — `b03823d`

- `[x]` **L1** the shadow map reaches the panels, so a shelf darkens the back panel and a niche reads
  Why: The ground shadow says what stands on the floor and says nothing about the inside of a
   cabinet: every joint between two surfaces is lit as if the two panels met at an infinite
   plane, so a shelf, a niche and a drawer front read as flat paint. The products that convince
   here — SketchUp, Rhino, Revit, Fusion — light the model from one shadow-casting sun and let
   every surface receive it. Owner's decision, 2026-11-17: filed now, after the ground shadow
   lands.
  Shape: One depth map from the key light over the scene's box — 2048^2, rebuilt on the same
   keys as the ground mask (a scene upload and a key-light turn) — sampled with PCF in
   `fs_mesh`, so a face darkens where another face stands between it and the sun. Bias is the
   whole design: a normal-offset bias keeps a panel from shadowing its own face, and the two
   coplanar cases — a band on a panel face and a shelf flush with a side — decide the constant
   and get a test each. The map reuses the scene's world-space baked vertex buffers, so it
   costs one depth target and no new geometry, and it needs its own ADR because it is the first
   pass that can cost a frame. Rejected for now: cascades (one cabinet is two metres), a second
   authored sun (ADR 0036 keeps one key), and screen-space AO, which cannot darken a surface
   that nothing covers.
  Done: A shelf 300 mm inside an open cabinet darkens the back panel behind it, and stops
   darkening it when the cabinet is opened to the sky; a lit box shows no acne on its own faces
   and no gap under a band; the ground mask and the map agree on one light; a probe shows the
   map does not rebuild while the camera orbits; the ADR is written and `cargo xtask ci` is
   green.
  `files: crates/render/src/lib.rs,crates/render/src/scene.wgsl,crates/render/src/pipelines.rs,crates/scene/src/lib.rs` — `ad54f85`

- `[x]` **U110** the ribbon keeps the shadow switch alone, and its intensity lives in Settings
  Why: Owner, 2026-11-17: «интенсивность оставить в настройках, в ленте оставить только
   вкл/выкл тени». U107 put the amount beside the switch so one feature had one site; the owner
   then could not find it there (X64 put the slider back in Settings › View beside the other
   two strengths) and has now decided the split: the ribbon carries the per-view switch alone,
   the workspace value is edited in Settings only.
  Shape: Remove the ribbon's value machinery: spec's VALUES, GroupValue, ValueSpec, ValueKind,
   value_of and VALUE_COLUMNS, toolbars' show_value, value_current, value_action, the
   shadow_strength field of RibbonView and RibbonContext, ToolAction::ShadowStrength and
   RibbonViewAction::ShadowStrength, scrub's width and COMPACT_FIELD_WIDTH, and the RibbonAsk
   field Document::show_ribbon returns for it — which goes back to reporting the product card.
   The shadow cell, its ToolKind, its key S, its inventory row and its artwork stay; the
   settings slider is the only editor of the intensity, which is what the value's own row in
   ViewportSettings already documents. A theme or strength repaint still goes through
   Display::repaints (X64), so nothing about the frame changes.
  Done: The View tab's Display group holds the Shadows switch and no number; the arrow keys and
   the field's drags no longer exist in the ribbon; Settings › View still edits the intensity
   and the reset restores it; a shot of the View tab shows the group without a field; cargo
   xtask ci is green.
  `files: crates/ui/src/toolbars.rs,crates/ui/src/toolbars/spec.rs,crates/ui/src/scrub.rs,crates/ui/src/editor/ribbon.rs,crates/ui/src/editor/tests.rs,app/src/document.rs,app/src/main.rs,plan/questions.md` — `c85bba4`

- `[x]` **U108** the view display: a compact shadow field, black outlines and a floor that does not hide what stands below it
  Why: Owner, 2026-11-17: the Display group's intensity field is wider than a three-digit
   percent needs; the form outlines are light on the dark theme where the owner wants them
   black; and a body below the floor is hidden by the plate, which he asks to see through while
   the shadow keeps working, or else as a floor-opacity setting.
  Shape: Scrub::width with COMPACT_FIELD_WIDTH, one cell wide, for a value whose range is a
   whole percent, and VALUE_COLUMNS = 1. The edge ink becomes one black constant for both
   variants: the edge buffer is built once and shared by every style (ADR 0070), so the ink
   cannot follow the style, and the wireframe then draws black lines on the dark background —
   plan/debt.md records it. The floor plate stops writing depth: it is drawn first and carries
   the shadow in its own fragment, so it keeps darkening the floor while a body below it draws
   over the plate instead of being culled behind it.
  Done: The Display group field is one cell wide and shows 100 %; a body below the floor shows
   through the plate and the plate still draws its shadow; the dark theme draws black form
   outlines; a shot pair shows the floor case; cargo xtask ci is green.
  `files: crates/ui/src/scrub.rs,crates/ui/src/toolbars.rs,crates/ui/src/toolbars/spec.rs,crates/render/src/geometry.rs,crates/render/src/pipelines.rs,crates/render/src/lib.rs,app/src/ui_shots.rs,plan/debt.md` — `8fe2eb5`

- `[x]` **X64** the grid and outline display strengths reach nothing
  Why: Owner, 2026-11-17: «не работает настройка силы сетки и контура». Measured:
   `ViewportSettings::grid_strength` and `edge_strength` are read by nothing but the Settings
   window — no crate outside `crates/ui/src/settings.rs` names either constant — so U64 shipped
   two sliders that paint no pixel. The shadow's slider was the only one ever wired, and only
   because U44/X62 routed it through the frame.
  Shape: One conversion (`ui::display::display_strength`) from the whole percent to 0..1, and
   the frame carries the three numbers as data the renderer reads when it builds the lines:
   `Grid::ink_strength` scales the grid inks' alpha in `grid_vertices`,
   `SceneFrame::edge_strength` is the outline ink's alpha in `edge_color`, and the shadow keeps
   its per-view uniform (U107). The line pipeline gains `ALPHA_BLENDING` — without it an alpha
   is ignored — which leaves every opaque line (the selection, a path, an envelope) unchanged.
   `Display::repaints` decides the re-upload: the three strengths live in the ink the buffers
   are built from, so a change repaints the frame and re-evaluates no node, while the shadow's
   intensity stays a uniform and costs nothing.
  Done: A grid at 0 % hides and at 100 % draws the theme's ink; an outline at 0 % leaves the
   fill alone; a theme switch keeps all three strengths;
   `target/ui-shots/display-strength-{full,none}.png` show the three at their strengths and at
   zero; `cargo xtask ci` is green.
  `files: crates/scene/src/lib.rs,crates/render/src/lib.rs,crates/render/src/geometry.rs,crates/render/src/pipelines.rs,app/src/document.rs,crates/ui/src/settings.rs` — `2648f39`

- `[x]` **U107** a shadow is an attribute of the view, with one intensity control beside it
  Why: The shadow is controlled in two places today: a checkbox in the viewport cluster's
   display-settings popover and a strength slider in Settings › View, and the frame takes the
   result globally, so two split views cannot disagree. The owner asks for the shadow to be a
   view mode with its own intensity control, 2026-11-17.
  Shape: A view owns its shading style; it now owns its shadow too. `Leaf` gains the switch
   beside the style, `ViewSpec` carries the resolved `ContactShadows`, and the frame keeps
   colour, strength and the mask as workspace data, so one split cell draws a shadow while its
   neighbour does not. One control site: the View tab's display group holds a *Shadows* toggle
   with its key and, beside it, the intensity slider that leaves Settings › View, reading and
   writing the active view; the popover checkbox goes, because two controls for one value
   disagree eventually. A sixth `ShadingStyle` is rejected: a shadow combines with every face
   style, so the list would have to grow to ten. The switch, the key, the icon, the label in
   both languages and the inventory row ship in one change (the place-capability procedure).
  Done: The View tab row toggles the active split view and leaves its neighbour drawing what it
   drew; the intensity reaches the frame without an upload; the removed popover control leaves
   no orphan message, key or test; the icon is authored under `assets/icons`, has its README
   row and its empty-file fallback test; `cargo xtask ui-rules`, `cargo xtask skills` and
   `cargo xtask ci` are green.
  `files: crates/scene/src/lib.rs,crates/render/src/lib.rs,crates/ui/src/display.rs,crates/ui/src/toolbars.rs,crates/ui/src/toolbars/spec.rs,crates/ui/src/toolbars/ready.rs,crates/ui/src/inventory.rs,crates/ui/src/settings.rs,crates/text/src/messages.rs,crates/ui/src/icons.rs,app/src/view_layout.rs,app/src/view_cluster.rs,app/src/document.rs,app/src/main.rs,app/src/shortcuts.rs,app/src/ui_shots.rs,assets/icons,assets/README.md` — `85f1bfe`

- `[x]` **X62** a turned round body loses its contact shadow or draws one of the box of its box
  Why: Measured 2026-11-17: `target/ui-shots/probe-shadow-on.png` and `probe-shadow-off.png`
   are identical pixel for pixel, so the pass that shipped draws nothing a person can see.
   Three independent reasons. (1) The ellipse is hidden by construction:
   `SHADOW_FOOTPRINT_SCALE` keeps it inside the body's own footprint while the body stands on
   the same plane, so the body covers all of it; the only pixels it ever owns are the ones seen
   through the sub-millimetre gap `FLOOR_TOLERANCE_MM` allows, which is why lifting a body by 1
   mm removes it and lifting it by 0.4 mm makes it appear. (2) It exists only for a body that
   rests on the floor, and almost nothing in furniture does. (3) Black over a near-black
   background is no shadow: at 1.6x the footprint and 100 % strength it is still invisible on
   the dark theme, and only the light theme reads (`probe-light-on.png`); the same measurement
   at the shipped 0.92 and 40 % shows nothing in either theme. The shape is the box of the
   turned box, which is the defect the entry was filed for. Owner's decision, 2026-11-17: the
   shadow is replaced rather than repaired.
  Shape: Delete the ellipse and everything that derives it: `ContactShadow`,
   `ContactShadow::from_bounds`, `SHADOW_FOOTPRINT_SCALE`, `FLOOR_TOLERANCE_MM`,
   `SHADOW_GROUND_Z_MM`, `shadow_geometry`, `SHADOW_SEGMENTS`, `MAX_CONTACT_SHADOWS`, the
   shadow pipeline and its depth state, the shadow-centre fixups in `SceneFrame`'s move and
   turn, and `SubtreeBounds::solid` with them — a shadow that is no longer derived from a bound
   is what closes this defect. In its place, three parts. (1) A floor plate: one unlit quad on
   `z = 0` across the grid's extent, single-sided so a view from below does not lose the model
   behind it, its colour a `SceneColors::floor` per variant (the dark one a few steps above the
   background, because a shadow has to darken something). (2) The mask: the frame's drawables
   projected along the key light onto that plane into one 2048^2 single-channel texture — a
   coverage render with no depth compare, so it has no bias and no acne — blurred by two
   separable passes to a 30–40 mm penumbra and sampled by the plate's fragment shader as `1 -
   strength * mask`. (3) The rebuild: once per scene upload and once per key-light turn, never
   per frame; the camera moving costs nothing. `ContactShadows` (switch, strength, colour)
   stays as the frame's settings and keeps meaning what it says,
  Done: A box standing on the floor casts a mask whose offset matches the key light's elevation
   (a test on the projection, no GPU), so the shadow is never under the body; a body 1 mm above
   the floor and a body 300 mm up both cast one; a turned 50 mm ball casts a disc and not a
   box; orbitting the camera and moving the pointer rebuild nothing while an edit rebuilds the
   mask once (a probe that counts rebuilds); the shadow reads in both themes, shown by a
   picture in `target/ui-shots`; and `cargo xtask ci` is green.
  `files: crates/scene/src/lib.rs,crates/render/src/lib.rs,crates/render/src/geometry.rs,crates/render/src/pipelines.rs,crates/render/src/scene.wgsl,crates/render/src/gpu.rs,crates/render/src/cache.rs,app/src/scene_build.rs,app/src/document.rs` — `52874fd`

- `[x]` **X61** a fine sphere loses its meridians, so its poles read bald
  Why: Observation: on a 50 mm ball, raising the side count removes longitudinal lines instead
   of adding them, and the poles lose every meridian, so the cap draws as bare concentric rings
   and reads bald. Measured on the mesh, 16 bands, counting display edges by direction: 32
   sides gives 480 ring + 448 meridian edges, 64 gives 960 + 760, 128 gives 1920 + 512 and the
   survivors sit only in the equatorial band (|z| <= 14.4 of 50 mm), while 160, 200 and 256
   sides give 2400, 3000 and 3840 ring edges and no meridian at all. Expectation: the edge pass
   draws the mesh it has, so a finer ball shows more meridians, never fewer, and the pole keeps
   them up to the last band. Suspected cause, measured: mesh_edges in crates/mesh/src/lib.rs
   keeps an edge only when the two faces across it turn by more than COPLANAR_COS, and that
   constant is 0.999, which is acos 2.56 degrees. The margin is read from face normals, not
   from the ideal geometry, and the normal of a latitude quad tilts with latitude: near the
   pole the band is short and the quad is a long radial strip, so its normal is tilted and the
   fold across a meridian edge falls under 2.56 degrees there first; the same ball's ring fold
   is 180 / bands = 11.25 degrees at 16 bands, which is why only the meridians go. The margin
   hides the longitudinal edges of any finely tessellated smooth body, not only a sphere's.
   Measured while choosing a new value: 0.999999 (0.08 degrees) keeps every meridian of a 256 x
   16 ball and still drops a quad's diagonal and a flat cap's subdivision, while 0.99999999
   starts drawing the quads' diagonals as hatching.
  Shape: One margin, lowered to what coplanar means for micrometre-rounded coordinates: about 1
   - 1e-6, 0.08 degrees, instead of 0.999. The meaning of the test stays: a quad's diagonal and
   every inner edge of a subdivided flat cap are dropped, a cube's ninety-degree fold and a
   fine sphere's meridians are drawn. Say in the constant's doc comment that the margin guards
   rounding noise and is not a display radius, and that a viewer-facing smooth ball keeps its
   graticule. What is not in scope: no change to the triangulation, the pole fan or the
   sphere's parameters, and no change to the 4 M line-vertex budget, which X60 owns; a 256 x 16
   ball does grow from 3840 to 7936 display edges, so re-measure the [perf] entries in
   plan/debt.md with X60 rather than here.
  Done: A 50 mm 256 x 16 sphere's display edges hold a meridian at every band and a ring at
   every latitude, and the default 32 x 16 wireframe is unchanged; a flat quad still shows its
   four boundary edges and no diagonal, and a flat cap split into many triangles shows no inner
   edge; the constant's doc says the margin covers rounding noise, not a display radius; cargo
   xtask ci is green.
  `files: crates/mesh/src/lib.rs` — `be5f4a7`

- `[x]` **X59** a click ray-casts every triangle of every object in the scene
  Why: Observation: a click costs every triangle in the scene. ray_hit_drawable
   (crates/scene/src/ray.rs) loops over the whole index buffer of the drawable and transforms
   every vertex it touches, and pick_scene (app/src/mesh_pick.rs) calls it for every drawable
   of the frame, so the work is O(total triangles) per click with no early reject. Measured in
   the headless probe: 16 / 64 / 161 ms per pick at 500 / 2 000 / 5 000 spheres (0.48 M / 1.9 M
   / 4.8 M triangles); 5 000 boxes pick in 0.2 / 0.8 / 2.2 ms because they are cheap. A click
   that takes 160 ms reads as a frozen window, and the press that opens the rubber band tests
   every object as well (pick_surface and the band's start). Expectation: a click costs a small
   multiple of the objects, not of their triangles.
  Shape: Reject first: give every drawable its world AABB (the value X56 and X58 cache) and
   intersect the ray with it before touching vertices; the box test is eight comparisons and
   drops almost every object of a dense scene at the first step. Then, for the drawables that
   survive, keep the current per-triangle loop until a measurement says otherwise — a BVH over
   the frame's triangles is the next step and needs a build cost the cache can pay once per
   mesh. The band's start test and pick_surface go through the same narrowing.
  Done: A test builds a dense scene and asserts a pick over empty space touches no triangle (a
   counter is exposed for the test), and that a pick over the model returns the same id as
   before; the measured pick time at 5 000 spheres drops below 20 ms in the probe and the
   [perf] entry in plan/debt.md is re-measured.
  `files: crates/scene/src/ray.rs,app/src/mesh_pick.rs` — `bb3ec52`

- `[x]` **X58** the viewport draws every object in the scene, on screen or not
  Why: Observation: the viewport draws every drawable of the frame, on screen or not.
   draw_order is built as the whole index range (crates/render/src/lib.rs), the draw loop walks
   it, and the edge pass is one flattened list of every mesh edge in the scene; nothing tests a
   drawable against the camera's frustum. A cabinet with a wall of 5 000 objects therefore pays
   for all of them in every frame — triangles, edges and stencil passes — even when the view
   holds one shelf, which is what an orbit or a zoom on a dense scene feels like. Measured in
   the headless probe: 500 / 2 000 / 5 000 spheres are 0.48 M / 1.9 M / 4.8 M triangles and 9.5
   ms of an empty frame at the top count, so the GPU cost is already the dominant term and it
   is spent on invisible geometry.
  Shape: Keep a world AABB per drawable in the frame (the same box X56 caches, so the two tasks
   share one value) and skip a drawable whose box lies outside the camera's frustum before it
   enters draw_order and the edge list. The draw order stays the same for what survives, and
   the stencil slot and the centres are indexed by the same drawable, so the culling is one
   filter over the frame's own data and not a second pass. Frustum planes come from the camera
   the renderer already reads.
  Done: A test with the camera inside a dense scene asserts that only the drawables whose world
   box meets the frustum are drawn and their edges are kept, that a drawable partially behind
   the eye is not dropped, and that framing the whole scene draws every drawable again; the
   count of drawn drawables is exposed for the test.
  `files: crates/render/src/lib.rs,crates/scene/src/lib.rs` — `9167b0d`

- `[x]` **V6** there is no cone primitive
  Why: There is no cone: the Model tab lists cuboid, cylinder and sphere, and
   `assets/icons/primitives/cone.svg` is empty although U46 counted it as declared. The owner
   needs a truncated cone for a leg or a turned blank, and a sharp one when the top radius is
   zero.
  Shape: Add `Primitive::Cone { base radius, top radius, height, segments }` with the same
   validation as the other bodies, its parameter row in the card, and a draw method that takes
   the base circle first (by the circle stages, once V4 lands) and then pulls the height, with
   the top circle as a typed radius on the pull card (zero allowed). `crates/param` builds the
   frustum, and zero top radius builds the apex without a degenerate cap.
  Done: A cone is drawn from a base circle and a height, the card edits both radii and the
   height, a zero top radius builds a sharp cone with no top face, and tests cover the frustum
   volume and the sharp case; the icon is drawn and passes the icon test.
  `files: crates/param/src/primitive.rs` — `00c8795`

- `[x]` **X63** identical created objects all carry the same name in the tree and the card
  Why: Observation: every created object is named after its shape alone (ui/editor/creation.rs:
   primitive.kind().label(), and the fixed words Assembly, Camera, Light), so a scene of five
   identical spheres shows five rows called Sphere in the tree and five identical titles in the
   card and the undo history; nothing on a tree row tells one from another, and a maker who
   wants the third sphere has to guess by eye. Expectation: a created node carries a number
   that no sibling already carries — Sphere, Sphere 2, Sphere 3 — so every row of the tree
   names one object, and a rename or a delete leaves the rest as they were.
  Shape: One document query, Project::unique_child_name(parent, base), in model: the first free
   base, base 2, base 3 among the parent's children, decided on read, so nothing rewrites a
   stored name and no command learns a second naming rule. The creation paths in
   ui/editor/creation.rs ask it for the default name they already build; a name the user types
   stays theirs. The tree draws the stored names, so the tree, the card, the status bar and the
   undo history read one string.
  Done: A model test creates three siblings through unique_child_name and asserts Sphere,
   Sphere 2, Sphere 3, that a free number is reused after a sibling is renamed away, and that
   two different parents each start at Sphere; an editor test asserts the third created
   sphere's stored name ends in 3.
  `files: crates/model/src/project/query.rs,crates/ui/src/editor/creation.rs,crates/ui/src/scene_tree.rs` — `2cf4064`

- `[x]` **U106** the projection readout becomes an on-screen display with a frame rate and the scene's cost
  Why: Observation: the corner display under the orientation cube names only pitch, yaw, roll
   and the projection, and the program reports no frame rate, no frame time and no scene cost
   anywhere. A 5 000-object scene therefore reads as jerky with nothing to measure it against:
   the two filed defects (X58 draws every drawable, X59 ray-casts every triangle per click)
   were found with a throwaway probe, not with the editor, and a maker who reports a slow scene
   has no number to send. Expectation: the switch that draws the corner text draws one
   diagnostic block instead: the camera line it has today, the frame rate and frame time, the
   object and triangle count of the frame, and the cost of the last rebuild, upload and pick,
   each measured where the work happens.
  Shape: Rename the switch to Show the on-screen display and make the block its own module
   (app/src/osd.rs) instead of a line owned by gizmo.rs: the cube keeps the cube, the block
   keeps the numbers, and the block no longer disappears when the cube is turned off. The frame
   rate is an exponential average of egui's stable_dt, so one slow frame does not swing it; the
   scene cost is a sum over the uploaded frame's drawables, counted only while the block is on.
   The rebuild, upload and pick durations are recorded by the code that spends them
   (Document::refresh, upload_scene, the pick helper) and read on the next frame. While the
   block is on the window repaints every frame, because a rate measured on an idle window is a
   lie.
  Done: A test drives the block with a fixed frame time and asserts the printed rate; a test
   asserts the block names the frame's objects and triangles for two drawables; a test asserts
   the block is drawn only while its switch is on; the camera line keeps its existing test.
  `files: app/src,crates/text/src/messages.rs` — `8a3bb66`

- `[x]` **X60** a dense scene silently loses the wireframe after four million line vertices
  Why: Observation: in the edges styles (shown with edges, or edges through the faces) the 5
   000-sphere stress scene draws the wireframe on the nearest balls only — about 1 400 of 5
   000, fewer than half — and the rest render as solid triangles. Reproduced on 2026-11-17 in
   the live window with target/stress-5000.z3l. Expectation: the style draws the edges of every
   drawable in the frame, or the frame is refused with a sentence; it never silently stops
   after a fixed budget. Suspected cause, measured: edge_geometry in
   crates/render/src/geometry.rs flattens every drawable's edges into one line list and breaks
   when the list reaches MAX_VERTICES = 4 000 000, after which every later drawable's slice has
   vertex_count 0 and the pass draws nothing for it. A default 32 x 16 sphere has 1 440 edges
   (480 ring, 512 spoke, 448 triangle diagonal) = 2 880 line vertices, so the budget covers 1
   388 spheres — 27.8 % of 5 000 — and the same cap truncates the polylines and the product
   envelopes of a frame with as many items. The face pass is per drawable and is not affected;
   only the flattened line buffers are.
  Shape: Keep the allocation guard, drop the silence. Until X57 gives every mesh its own edge
   buffer, split the frame's line list into as many buffers as the budget needs and draw them
   all: a LineList owns a small vector of buffers and each slice names buffer plus range, so 4
   M stays a per-buffer limit instead of a per-frame cut-off. A frame that truly exceeds what
   the device can hold is refused with a readable sentence instead of being drawn in part. When
   X57 lands, an edge buffer belongs to the mesh and the truncation disappears with the shared
   list.
  Done: The stress scene at 5 000 spheres shows the wireframe on every ball in both edges
   styles, with the same stencil rule per drawable as before; a test builds a line list of more
   than 4 M vertices and asserts that every slice keeps its vertices and that the number of
   buffers grew instead of the vertex count being cut, and that an upload past what the device
   accepts is the readable error; the [perf] entries in plan/debt.md are re-measured.
  `files: crates/render/src/geometry.rs,crates/render/src/lib.rs` — `62d2bab`

- `[x]` **X57** an edit re-uploads every GPU buffer and the whole edge list
  Why: Observation: an edit re-uploads the whole scene. ViewportRenderer::upload
   (crates/render/src/lib.rs) creates a vertex and an index buffer for every drawable of the
   frame on each rebuild, and edge_geometry (crates/render/src/geometry.rs) rebuilds one
   flattened line list over every mesh edge; the grid, the polylines, the product envelopes and
   the contact shadows are recreated too. A rebuild happens on every revision move, so changing
   one panel's thickness in a cabinet of 5 000 objects recreates 5 000 buffers and re-uploads
   millions of triangles and their edges. Measured CPU per edit is 27 / 109 / 285 ms at 500 / 2
   000 / 5 000 spheres, and the GPU side is not measured at all today because the headless
   probe has no adapter. Expectation: a rebuild uploads only the drawables whose mesh handle or
   transform changed, and the edge list grows and shrinks by the same difference.
  Shape: Key the GPU buffers by what they were built from — the mesh Arc pointer plus the world
   transform (or by node id and the transform pair) — so an unchanged drawable keeps its
   buffers and only the changed ones are recreated; keep one buffer per unique mesh and a
   per-drawable transform where the transform can stop being baked into the vertices. Build the
   edge list per mesh and concatenate the slices for the frame instead of regenerating line
   vertices for every edge on every upload. Free the buffers of drawables that left the frame.
   Full detail lives in the two [perf] entries of plan/debt.md.
  Done: A test with two scenes that differ in one drawable asserts that the upload creates one
   new vertex and one new index buffer, and that the untouched drawables keep the same wgpu
   buffer handles; the edge list of an unchanged drawable is not rebuilt; the [perf] entry in
   plan/debt.md is re-measured in the live window.
  `files: crates/render/src/lib.rs,crates/render/src/geometry.rs,app/src/document.rs` — `35a6fb7`

- `[x]` **X56** an edit rebuilds the world box of every mesh, vertex by vertex
  Why: Observation: one edit anywhere costs the whole scene. Measured in a headless probe
   (app/src/frame_tests.rs, dev profile with opt-level 2, 5 000 root spheres of 32 x 16): 27 /
   109 / 285 ms of CPU on every revision move at 500 / 2 000 / 5 000 objects, and the numbers
   are identical whether zero or one mesh was rebuilt (evaluate_warm equals one_changed in the
   probe recorded in plan/debt.md). Expectation: an edit costs its changed nodes plus one walk
   of the tree, not the vertex count of the whole scene. Suspected cause, measured:
   Bounds::include_mesh in app/src/scene_build.rs transforms every vertex of every mesh to find
   its world box, and collect_panel and collect_object call it twice — once into the subtree's
   all box and once into solid; a 32 x 16 sphere is 896 vertices, so 5 000 of them are 9 M
   transforms per rebuild, while 5 000 boxes of 8 vertices cost only 24 ms, which is the walk
   itself (about 5 us per node).
  Shape: Compute a local AABB once per mesh (geom::MeshData or the mesh cache entry) and turn
   its eight corners into the world box in one pass per drawable, feeding all and solid from
   the same box, so a rebuild stops looking at vertices. If the eight-corner box is too loose
   for a rotated object — it is the box of the rotated box — keep the tight world box on the
   cache entry keyed by (mesh, placement) and copy it when the node did not move. The container
   level bounds still come from the children, and the frame-all bounds stay conservative by the
   same rule.
  Done: A headless test builds 5 000 spheres, moves one and asserts the rebuild transforms no
   vertex and stays under 50 ms on this machine; the bounds still contain every drawable and
   match the per-vertex bounds at the default scene; the [perf] entry in plan/debt.md is
   re-measured with the new numbers.
  `files: app/src/scene_build.rs,crates/geom/src/lib.rs,crates/mesh/src/lib.rs` — `808ba22`

- `[x]` **X55** a sphere reads sharp at its poles, as if the radial segments were missing there
  Why: Observation: at the default 32 x 16 the ball reads sharp at both poles — the cap is a
   fan of 32 long thin triangles and the edge pass draws the fan as a star, so the sphere looks
   like it lacks radial segments at the ends. Expectation: at the default tessellation the ball
   reads round at the poles, with a cap no wider than the band beside it, while the stored side
   and band counts keep promising the same faces and vertices. Suspected cause, measured:
   sphere_mesh in crates/mesh/src/primitive.rs spaces the latitude bands uniformly in z (z = -r
   + 2 r band / bands), so with 16 bands the first ring has the radius sqrt(r^2 - (r -
   2r/16)^2) = 0.484 r, and the pole is joined to that ring by one triangle per side; the
   ShadedWithEdges pass paints those long edges verbatim. The counts themselves are right:
   face_count is segments x bands and vertex_count is 2 + segments x (bands - 1).
  Shape: Spacing only: distribute the bands by latitude angle instead of by z, z = r cos(pi
   band / bands) and ring = r sin(pi band / bands), so every band spans one meridian step and
   the pole cap is the first band (0.195 r at 16 bands). Keep the stored segments and bands and
   the counts they promise, so the card, the schema and the mesh_counts test are untouched, and
   the phantom (drawn from the radius alone) needs nothing.
  Done: The default 32 x 16 sphere has its first ring r sin(pi/16) from the pole, every band
   covers one equal meridian step within rounding, and the counts, bounds and outward normals
   are unchanged; a mesh test asserts the pole ring's radius and that no band spans more than
   twice another, and the ball is looked at once in the live window at the default size.
  `files: crates/param/src/primitive.rs` — `06ae440`

- `[x]` **K5** the program cannot open a scene named on its command line
  Why: Observation: `z3l cabinet.z3l` prints «`cabinet.z3l` is not a command; run `z3l --help`»
   and the window opens only with no argument at all, so a double click on a scene in a file
   manager, a script or a debug session that wants one saved scene needs a manual Open through
   Home first — a 5 000-sphere stress scene cannot be handed to the editor at all. Expectation:
   one scene path as the argument opens that scene in a tab, exactly as the File menu's Open
   does, and a path that cannot be read leaves the window open on the readable sentence instead
   of exiting. Suspected cause: cli::parse recognises no argument, --help and export only, and
   main passes nothing to run_window.
  Shape: One new command: Command::Scene(PathBuf) for a first word that ends in .z3l. Whether
   the file exists is the opener's business, so a typo reaches the window's error line instead
   of an exit; a second path or a word that is not a .z3l stays a usage error, and USAGE names
   the form. main::run_window takes the path and calls the existing App::open_tab after
   App::new, reporting a failure through App::failed so the window stays open; nothing else
   about opening changes, because the tab, the recent list and the catalogue are the same path
   the menu uses.
  Done: z3l <scene.z3l> opens that file as the active tab; a missing or malformed scene keeps
   the window open and shows the sentence in the status bar; z3l, z3l --help and z3l export are
   unchanged; parse tests cover one path, one missing .z3l, a second path and a bare word.
  `files: app/src/cli.rs,app/src/main.rs` — `adec943`

- `[x]` **V5** a sphere has one click and one method
  Why: A sphere is put down in one click and sized in the card: there is no first point, no
   phantom and no second gesture, and it has one method. The owner asked for a step-by-step
   build (centre, then drag the radius with a phantom of the sphere) and for the three methods
   a solid modeller offers: centre and diameter, and three points that may be picked as
   tangencies on a face plane.
  Shape: Make the sphere a drawn primitive like the others: stage one places the centre, stage
   two drags the radius with a translucent phantom sphere and the R/Ø plate; the card keeps the
   segment counts. Add the diameter method (the plate reads Ø, the sphere the same) and the
   three-point method, which circumscribes the sphere through three points — each point may
   come from a face-plane tangency snap, so the snap result is a point, not a new pick mode.
   Methods live in `DrawTool` and the ribbon map like the circle methods.
  Done: A sphere is built centre-then-radius with a phantom, by centre and diameter, and by
   three points including tangency picks; each method is a stage table entry with its plates,
   and a test asserts the radius each method produces against a known three-point set.
  `files: crates/model/src/primitive.rs,crates/param/src/lib.rs,crates/ui/src/draw.rs,app/src/document.rs` — `949cf7e`

- `[x]` **V4** a box and a cylinder are drawn by their own gesture, not by the contour grammar
  Why: A box and a cylinder are drawn by their own box gesture, with their own rules, so a
   primitive does not know the sketch grammar: a rectangle cannot be built from its centre, its
   edge or its diagonals, and a circle cannot be built by a diameter or by three points
   although both figures exist for a flat contour. The owner asked for one grammar: the profile
   is drawn as a flat contour with every method the sketch offers, then the body is built on Z.
  Shape: Compose the primitive out of the two things that already exist. The base is an
   ordinary `DrawDraft` on the work plane — the rectangle tools for a box, the circle tools for
   a cylinder — committed to a profile (a `Path` in the local plane); the height is the pull
   the extrusion already reads, with the same H field. The primitive stores its profile and
   height instead of three sides (schema bump under ADR 0096), `crates/param` builds the same
   solid from the profile, and the primitive parameter card edits the profile through the
   contour editor. The box gesture stays for a product envelope, which is not a primitive.
  Done: A box is drawn as a rectangle by any of the four rectangle methods and a cylinder as a
   circle by any of the three circle methods, each with its own plates; the body is built on Z
   from the profile; the card edits the profile; a test builds each method and asserts the
   resulting solid matches the old parameter shape.
  `files: crates/model/src/primitive.rs,crates/ui/src/draw.rs,app/src/document.rs,crates/ui/src/toolbars/spec.rs` — `6768efb`

- `[x]` **U104** the extrusion card offers create and cancel beside its height
  Why: The floating card of an extrusion offers a create tick and a cancel cross beside its
   height. The owner wants the card to carry only the height — no units, no words, just H —
   because the gesture already has the Enter and the Escape, and the card is a number, not a
   dialog.
  Shape: Drop the two buttons from the extrusion card and keep the one height field, labelled
   `H` and drawn without a unit (the plate rule of the sketch fields). Enter commits and Escape
   cancels exactly as they do now, and the card keeps its place beside the pointer. The field
   becomes the only control that takes the keyboard.
  Done: The card draws one H field and no tick or cross; a frame test asserts the card holds
   exactly one field and that Enter commits while Escape cancels.
  `files: app/src/extrude_gizmo.rs` — `29a3d47`

- `[x]` **U103** there is no rubber-band selection
  Why: There is no way to select several objects with the pointer: a press either picks one
   node or orbits. The owner asked for the AutoCAD rectangle — left-to-right and top-to-bottom
   takes what it encloses, right-to-left and bottom-to-top takes everything it touches.
  Shape: Add a selection drag to the viewport: a press on empty space draws the rubber band,
   the direction of the drag decides the rule (screen-space corner order, not the world), and
   the release applies it through the selection API the Shift/Ctrl work introduces, so a band
   can also add. The band is chrome paint under the work cursor, and a press with no travel
   stays the plain click that orbits nothing. Picking must test the projected silhouette of
   every scene object, not the mesh.
  Done: A band dragged left-to-right selects only the objects it encloses, one dragged the
   other way selects every object it touches, the rule follows the drag direction in a test
   with objects inside and straddling the band, and the band draws only while the pointer drags
   on empty space.
  `files: app/src/document.rs,crates/ui/src/editor/selection.rs` — `f251903`

- `[x]` **U102** a selection cannot be added to or removed from
  Why: A selection is one object: a click replaces it, and there is no way to add or remove
   one. The owner asked for the CAD habit — Shift adds, Ctrl removes — and for the order of
   selection to be remembered, because a loft through several sections needs to know which
   profile came first.
  Shape: Add a selection order and the two modifiers in the one place a viewport click and a
   tree click both reach (`select_viewport_hit`, `Selection`). Shift on a click adds the picked
   id at the end of the order (or removes it on a second click, the toggle a person expects);
   Ctrl removes it and only it; a plain click replaces. Keep the order as view state in the
   session, not in the document, and expose it read-only for the future loft. The tree and the
   viewport must agree.
  Done: Shift-click builds an ordered set, Ctrl-click removes one member, a plain click
   replaces, and a test asserts the order survives a toggle of a member and is cleared by the
   replacement; the scene draws the added members as selected.
  `files: crates/ui/src/editor/selection.rs,app/src/document.rs,crates/engine/src/session.rs` — `803e74a`

- `[x]` **X54** a click on a widget over the scene commits the running draft's next point
  Why: Observation: with a line tool armed and waiting for its next point — the segment after a
   straight line's start, a point of an arc — a click meant for something other than the scene
   fixes the plate: the length is set and the line commits at it, the arc takes its second
   point there. The owner names the surfaces: the axes widget in the view's top-right corner,
   and any of the two panels. Reproduced on 2026-11-16 in a headless frame test: a line with
   its start placed, the pointer 200 × 37 points right of it, a press on the left panel, then a
   hover 400 points further on — the length plate hands over the rounded text of its live value
   (772.3 for a live 772.3341245859851) when it loses the keyboard, locks `Length = 772.3`, and
   the length stays there wherever the pointer goes. Expectation: a press outside the plates
   takes nothing from them — the point being placed keeps following the pointer, and only a
   number the person typed, or the Enter key, becomes a promise. Suspected cause, measured:
   `Scrub` commits its text whenever the field loses the focus (`crates/ui/src/scrub.rs`, the
   `enter || lost || due` branch, `commit = parsed != old`), and the text is not the value but
   `number_text(old, decimals)` — one decimal for every parameter but `Sides`
   (`FieldParam::decimals`) — so a live value almost never round-trips and a blur is a commit;
   `FieldSet::show` turns every non-zero commit into a lock, and the plate takes the keyboard
   by itself because `FieldSet::new` requests it. The press does reach the widget it was aimed
   at: the trace of a real run shows the axes widget swallowing the click (`on_chrome=false`,
   `clicked_p=false`) while the plate behind it hands its number over.
  `files: crates/ui/src/scrub.rs,crates/ui/src/point_fields.rs,app/src/draw_gizmo.rs,app/src/frame_tests.rs` — `4e609a7`

- `[x]` **X53** the line list has a by-angle row that draws nothing
  Why: The line list offers «by angle» with no glyph and no action: the row is declared as a
   planned method (`icon: None, run: None`), so it draws blank and runs nothing. The owner
   tried it and it did nothing.
  Shape: Make it a real method: a start point, then an angle and a length typed in the plates
   (the same length/angle pair a segment already reads), committed as one open `Path` of a
   single line. The angle must be read with the rule ADR 0134 settles, and the stage declares
   its two numbers so `every_shipped_tool_declares_its_numbers` covers it. Add
   `assets/icons/contour/line-angle.svg` (a line at an angle to a dashed datum, draw ink plus
   the reference ink for the datum) and its row in `assets/README.md`.
  Done: The row draws a glyph, runs, places a line of the typed angle and length from the
   clicked start, and a test asserts the committed segment; the icon passes the footprint and
   coverage test.
  `files: crates/ui/src/toolbars/spec.rs,crates/ui/src/draw.rs,crates/ui/src/icons.rs,assets/icons/contour` — `c7cd17d`

- `[x]` **X52** the circle list has a tangent-to-two-lines row that draws nothing
  Why: The circle list offers «tangent to two lines» with no glyph and no action: the entry is
   declared as a planned method (`icon: None, run: None`), so it draws a blank row that runs
   nothing. The owner tried it and it did nothing.
  Shape: Build it as a real method: a `DrawTool::CircleTangent` that takes two picked line
   targets and a radius (or takes three clicks — two on the lines and a point), computes the
   centre in the wedge the two lines make, and commits one circle through the same
   `object.path.create` path as the other circle methods. Add
   `assets/icons/contour/circle-tangent.svg` to the guide (two lines tangent to a circle, draw
   ink) and its row in `assets/README.md`; declare the tool in `spec.rs` with its fields in
   `draw_fields.rs` and its stage table test.
  Done: The method draws its glyph, appears enabled in the circle list, builds one tangent
   circle from two picked lines, and a test places it against a known pair of lines; the icon
   passes the footprint and coverage test.
  `files: crates/ui/src/toolbars/spec.rs,crates/ui/src/draw.rs,crates/ui/src/icons.rs,assets/icons/contour` — `0883152`

- `[x]` **U105** the header carries the product wordmark, drawn from one asset
  Why: The header draws the name as a text label beside an 18-point placeholder mark whose
   drawing is a generic board with two shelves. A text label is not a mark: it renders in
   whatever face the platform picks, it cannot be sized or aligned to the row, and it repeats
   in a system font what the product's own drawing says better. The placeholder also drew in
   the accent, and the interface reserves that ink for action and selection.
  Shape: The asset becomes the Z3L wordmark the owner kept — one ink, viewBox 0 0 42 16 — and
   icons gains LOGO_ASPECT plus wordmark(ui, height, ink), which allocates the aspect's width
   and rasterises through the existing asset cache. The header draws it in the text ink at the
   row's height and keeps the name only as the hover and accessibility label; icons::mark goes,
   because a square slot for a wide mark can only letterbox it. assets/README.md gains a
   section saying this file is a mark and not an icon, and plan/map.md names it beside the
   header row.
  Done: The header draws the wordmark at the row's height in the text ink, and a test asserts
   that a textured rect of the wordmark's aspect is drawn there; the name is still reachable as
   a hover and accessibility label and the window title still reads PRODUCT_NAME; the asset is
   one ink and the loader tints it; assets/README.md, plan/map.md and ADR 0136 record the rule;
   cargo xtask ci is green.
  `files: crates/ui/src/icons.rs, app/src/header.rs, assets/logo.svg, assets/README.md, plan/map.md, docs/decisions/0136-the-wordmark-is-drawn-in-the-text-ink.md` — `8543b94`

- `[x]` **P16** the gate rejects a crate whose name equals a module it depends on
  Why: The crates carry bare names (ADR 0135), so a name can collide with a module: a crate
   that declares `mod scene;` and depends on the crate `scene` loses the crate, and `scene::…`
   resolves to the module — `E0425` at a line that does not name the cause (`plan/rename.md`
   §6). Layering alone does not prevent it, because a crate may legitimately name a module
   after a crate below it (`render` + `mod scene;`, `ui` + `mod model;`), and a prefix would
   only move the collision to a less likely name. Measured: with the module in place the check
   reports it, and it is clear on this tree.
  Shape: `cargo xtask layers` reads every workspace package from `cargo metadata`, parses its
   crate root (`src/lib.rs`, `src/main.rs`) with `syn`, and fails when a declared module has
   the same name as one of the package's non-build dependencies, naming both and the two ways
   out: rename the module, or write `::name::…`. A pure test covers the match and a
   comment-only `mod` line, and this tree must stay green.
  Done: `cargo xtask layers` fails on a crate that declares `mod <dependency>;` and passes on
   this tree; a test proves a comment-only `// mod fake;` is not a module; AGENTS.md §3 and the
   architecture skill state the rule; `cargo xtask ci` is green.
  `files: xtask/src/main.rs, AGENTS.md, .pi/skills/enforce-architecture/SKILL.md, .opencode/skills/enforce-architecture/SKILL.md` — `a895cd0`

- `[x]` **R1** draft: the pre-release rename gives the product name one home before anything is released
  Why: This task was not in the queue and no session started it: it ran when the owner
   commanded the release, and that command also named the product, which was the one input the
   entry could not supply. Until then it kept its place at the end of `## Next`, so the
   measured procedure in `plan/rename.md` did not get lost. The product name was hardcoded in
   the window title, the app name, the error text, the `.z3l` default and its filter, the
   settings directory and the path hints, so renaming after a release would have been a
   refactor instead of a constant.
  Shape: (1) Give the identity one home — `theme::PRODUCT_NAME` for the words, an `APP_ID` for
   the window class and the settings directory set through `ViewportBuilder::with_app_id`,
   `project::FORMAT` + `project::EXTENSION` for the file — and delete the hardcoded duplicates
   in `main.rs` (title, app name, error), `file_menu.rs` (the default file name and the filter)
   and `settings_store.rs` (three platform branches). (2) Rename the fifteen crates to bare
   names and move `apps/furnicraft` to `app/` at the workspace root, with the `sed` and `mv` in
   `plan/rename.md` and `cargo fmt --all` after them. (3) The four registers that must agree in
   that commit — the `CRATES` table and its tests in `xtask`, the crate map in `AGENTS.md` and
   `PROJECT.md`, the layer list in the architecture skill, and the path hints in
   `plan/BACKLOG.md`, `plan/map.md` and `plan/debt.md`, which the plan gate rejects once the
   path is gone. (4) The envelope `format` string and the golden's second line, leaving the
   `generator` fixture alone. No compatibility path: nothing is released, so the file format
   and the settings directory change outright.
  Done: A single constant decides the product name, and a test asserts that the window title,
   `app_id`, the settings directory and the open-dialog filter all read it, so a second rename
   cannot miss a copy. Measured on this tree: 2208 tests pass, clippy clean, `layers: ok`,
   `ui-rules: ok`, `plan: ok`, `docs: ok`, `skills: ok`; the mechanical commit touches 338
   files (2835 insertions, 3136 deletions) and changes no behaviour beyond the file extension
   and the settings path. `cargo xtask ci` is green.
  `files: plan/rename.md, crates/ui/src/theme.rs, crates/project/src/lib.rs` — `d4a56f3`

- `[x]` **X51** the arc's second click reads a length it never draws
  Why: While a three-point arc is being drawn, the second click shows a length plate whose
   number is the chord from the start to the through point — a distance the figure does not
   contain, drawn only as the dashed construction line. The owner could not tell what the
   number measured: the arc itself is not drawn yet, so the plate names a length against a
   figure that is not on screen.
  Shape: Decide what the second stage of Arc reads and draw the thing it measures. The owner's
  words — «draw L1 at once so it is clear what the distance is» — suggest the chord is the
  measurement and must be drawn as a real draft segment (solid draft ink from the start to the
  placed point) rather than as the dashed construction guide, with the plate on its midpoint,
  so the number and the line are one object. `PointState::construction` already carries the
  pair; the change is in `paint_guides`, `DrawDraft::preview` and the plate anchor. Confirm
  with the owner whether L1 names the first chord of the arc or the first plate of the set
  before drawing.
  Done: The second click of an arc draws the segment its length plate measures, in draft ink,
   and the plate sits on it; a frame test asserts the drawn segment and the plate's value agree
   at several pointer positions. The owner confirms the reading of L1.
  `files: crates/ui/src/draw_fields.rs,app/src/draw_gizmo.rs,crates/ui/src/guides.rs` — `17ae4b5`

- `[x]` **X50** the reference arc changes side every 90 degrees
  Why: The auxiliary arc and its plate flipped to the other end of the X axis at 90 and at 270
   degrees, so a pointer crossing the vertical axis made the guide jump sides while the hand
   was still drawing. The owner asked for the side to change only when the sweep passes 180
   degrees.
  Done: sketch_angle picks the end by the half-plane — +X for 0..=180, −X below — so the pair
   changes side once per turn, and a direction at exactly 180 stays with +X. ADR 0134
   supersedes the end choice of 0128 and states the cost; the plate and reference-arc tests are
   rewritten to the new table.
  `files: crates/ui/src/draw_fields.rs,docs/decisions/0134-a-sketch-angle-changes-side-once-per-turn.md` — `430d59b`

- `[x]` **U101** a dimension is capped at ten metres
  Why: Every dimension stopped at ten metres: MAX_CONTOUR_COORDINATE, the panel side, the
   primitive size and the container envelope were each a 10 m literal, so a field refused what
   a solid modeller accepts. The owner asked for a 1,000,000 mm ceiling, the SolidWorks one.
  Done: The four ceilings are 1000 m in one table of constants, the panel card and the
   primitive card take their field range from those constants instead of a literal, and the
   three tests that measured the old cap measure the new one.
  `files: crates/model/src/contour.rs,crates/model/src/panel/mod.rs,crates/model/src/primitive.rs,crates/model/src/container.rs` — `bdc7545`

- `[x]` **U100** a sketch plate writes its unit and accepts any character
  Why: The sketch plates carried their unit as a caption outside the box, which doubled the
   width of a field whose symbol (L, W, H, R, Ø, ∠) already names the quantity, and the
   editable text took any character and refused it only on commit. The owner asked for a
   minimalist field that takes a number and nothing else.
  Done: A sketch plate and a grip field draw no unit (the cards keep theirs), and the text
   buffer keeps digits, one decimal point and a leading minus, reading a comma as the point. A
   test holds the sanitiser and the coverage is a frame test.
  `files: crates/ui/src/point_fields.rs,crates/ui/src/scrub.rs` — `923b5d7`

- `[x]` **X49** a sketch plate stops under the pointer and the sketch stalls
  Why: A plate could settle under the pointer and stop the hand steering the sketch. Two
   causes: egui's constrain_to moved an area back inside the view at an edge after the layout
   chose its corner, and the stacking rule that keeps two plates apart could push one onto the
   pointer. The layout also did not know where the pointer was.
  Done: The layout fits each plate itself — so the rectangle it reasons about is the one that
   draws — and puts the pointer in the set of rectangles a plate may not cover: a plate the
   pointer reaches steps to the other side of its anchor, and one pushed onto it steps past it.
   The frame test measures the clearance at every stage of every tool and of a pending arc.
  `files: crates/ui/src/point_fields.rs,app/src/frame_tests.rs` — `923b5d7`

- `[x]` **X48** the extrude icon is a cuboid and shows no operation
  Why: The body-extrude glyph was a second cuboid: the same drawing the primitive cell uses,
   with no source, no operation and no result, which is the formula assets/icons/STYLE_GUIDE.md
   §2 asks for and the transition §8.3 describes. The owner asked for the familiar CAD sign — a
   plane with an arrow rising from it — and for the guide rule to be checked.
  Done: The icon is the flat profile lying on the work plane in the draw ink, the upward arrow
   of the operation in the model ink and the extruded face above it, inside the footprint and
   the 10–40 % coverage band. The guide already states OBJECT + ACTION METHOD + RESULT (§2,
   §8.3) and the emphasis ladder (§5.1); the extrude file was the one that broke it, and no
   other icon needed a redraw.
  `files: assets/icons/bodies/extrude.svg` — `2ac0df8`

- `[x]` **X47** a closed product offers envelope grips and can be resized
  Why: Selecting a product that was not the piece being worked in showed the three-length
   envelope grips, and a drag through them wrote product.envelope.set on a closed cabinet. A
   closed product is one object in the scene, not a box being sized (ADR 0098).
  Done: The grip target admits a product frame only while it is the open product and keeps
   admitting any cuboid part; the rule is one function, offers_grips, with its own test.
  `files: app/src/document.rs` — `d335ddd`

- `[x]` **X46** a furniture tool writes «open a product first» instead of its own name
  Why: With the product closed, every furniture cell wrote «Open a product first» in place of
   its own name and method, so the ribbon stopped saying which tool a dim cell is. The owner
   asked for that phrase to go.
  Done: The hint of a furniture cell names the tool and its method whether or not a product is
   open, and only a missing material is still spelled out; the cell stays disabled. The two
   toolbar tests assert the new wording.
  `files: crates/ui/src/toolbars/ready.rs,crates/ui/src/toolbars.rs` — `f39d580`

- `[x]` **X45** an inactive tool carries no tooltip
  Why: A disabled cell showed no tooltip at all. Every icon helper built its widget inside
   add_enabled_ui, and a widget inside a disabled ui is never hovered, so on_hover_text had
   nothing to answer; a greyed tool read as a dead square with no name.
  Done: A helper answers the pointer with on_disabled_hover_text when the control cannot run
   and on_hover_text when it can, so the hint — the button's accessible name too — is always
   there.
  `files: crates/ui/src/icons.rs` — `f39d580`

- `[x]` **X44** a rectangle side midpoint near the base corner collapses the figure
  Why: The owner dragged the midpoint of a rectangle side near the base corner and the figure
   collapsed to the minimum extent; the two sides away from that corner were fine.
   move_rectangle_midpoint read a side's sign from its parity alone, so side 3 (the negative
   first-axis side) and side 2 were treated as if they sat where sides 1 and 0 do: the dragged
   side and the frozen side shared one coordinate and the first pointer move folded the
   rectangle.
  Done: The sign is a table keyed by the side, and every one of the four sides is dragged in a
   test that asserts the frozen side stays and only the dragged extent changes.
  `files: crates/model/src/contour_frames.rs,crates/model/src/contour_edit.rs` — `1c552ca`

- `[x]` **X43** the sketch plates, the reference guide and the switch between tools
  Why: The owner's reclamation against C1-C5. (1) The first point of every sketch tool shows
   only the Y plate: the first stage reads the point itself as X and Y, both rows name the same
   anchor, and plate_corner places each plate at that anchor alone, so the later plate covers
   the earlier one. (2) Two plates overlap whenever their anchors land close: a segment's
   length plate sits on the chord's midpoint and its angle plate on the arc, and at some
   pointer positions the two rectangles intersect (screenshots 09-52-25, 09-55-03). Every plate
   is placed independently. (3) The reference guide is almost invisible: its dot is 0.4 points
   with a 0.22 light centre, and on a dark board the dark rim and the faint centre read as
   nothing (REFERENCE_DOT, REFERENCE_DOT_LIGHT, ADR 0127). (4) The reference axis and its sweep
   arc are drawn in screen space from the work-plane angles: guides::reference_between takes
   from/to in radians and a screen radius and draws a circle in the view, so in a perspective
   or axonometric view the arc is not the ellipse the plane really projects and the axis points
   in the wrong screen direction. Both the sketch gizmo and the contour latch's guide share the
   call.
  Shape: Lay the plates of one point out as one set: resolve every row's rectangle before
   drawing, using the plate size the last frame measured (a conservative estimate on the first
   frame of a stage) and stack a row that collides with an already placed one away from its
   anchor, so X and Y of the first point are two visible plates and no two plates ever cover
   each other. Sample the reference on the work plane — the axis as two points, the sweep as a
   polyline of one sample per degree — project every sample with the camera and hand the
   projected polylines to guides::reference, so the guide lies in the plane in every
   projection; the same change serves the latched corner move. Raise the reference dot and its
   light centre and widen the dot pitch until the line reads on a dark board, keeping the fixed
   two-tone pair of ADR 0121 and recording the new sizes in an ADR. Add frame tests that walk
   every drawing tool and every stage, hover each stage at several viewport positions and
   assert each declared row is drawn, inside the view and clear of the others, and that
   switching tools or to another creation mode mid-draft starts a clean stage.
  Done: No sketch stage hides a plate: the first point of every tool always draws X and Y
   apart, and no two plates intersect at any hover position or viewport edge; the reference
   axis and sweep are projected from the work plane in perspective and axonometric views,
   verified against a screen-space circle; the reference dot reads on a dark board; a table
   test covers every DrawTool and every stage of it, and a switch test covers tool changes
   after zero, one and two points, a pending arc and a non-drawing tool; cargo xtask ci is
   green.
  `files: crates/ui/src/point_fields.rs,crates/ui/src/guides.rs,app/src/draw_gizmo.rs,app/src/contour_gizmo.rs,crates/ui/src/theme.rs` — `1657e1e`

- `[x]` **C5** three ways to build a regular polygon and a rectangle on an angled base edge
  Why: The polygon cell offers one construction (inscribed, centre and rim) and declares a
   second that runs nothing (sketch.create.polygon.edge); the owner needs the circumscribed
   polygon and the polygon by an edge, each a cell of its own with the parameters at the
   cursor, and a rectangle grown from an angled base edge, which the tool set lacks.
   RectangleFromCenterDirected exists but predates the field rules.
  Shape: One draft builds all three: inscribed as today, circumscribed by the apothem (rim =
   apothem / cos(pi/n)), by edge (rim = side / (2 sin(pi/n)), phase shifted by half a step,
   built on the pointer side). The method is not stored: the result is the same regular polygon
   and the angle is a construction parameter, so no schema bump. Fields at the cursor are the
   radius or apothem, the second point angle and the side count. A new
   DrawTool::RectangleTilted takes a corner, a base edge and a height;
   RectangleFromCenterDirected is brought onto the same field rules. Three icons.
  Done: Each of the three polygon methods and the tilted rectangle builds the expected ring
   from typed values, tested against the model own vertices; the side count field is live and
   clamped to the model range; the phantom follows the pointer on the chosen side; three icons
   exist with README rows, the fallback test and inventory rows; no polygon or rectangle cell
   with run: None remains; cargo xtask ci is green.
  `files: crates/ui/src/draw.rs, crates/ui/src/toolbars/spec.rs, assets/icons/contour, crates/text/src/messages.rs` — `4fdda6f`

- `[x]` **C4** a circle by diameter and an arc from its start, end and radius
  Why: The circle cell and the arc cell each declare a method that runs nothing
   (sketch.create.circle.two-points, sketch.create.arc.three-points), and two constructions the
   owner needs are missing: a circle whose field is the diameter, and an arc given by its chord
   and radius, where the two possible centres are chosen by the side the pointer is on. The arc
   through three points already exists and stays the arc main face.
  Shape: DrawTool::CircleDiameter reads a diameter field at the second point;
   DrawTool::ArcByRadius takes a start, an end and a radius, and Path gains one constructor
   that picks the centre on the pointer side and refuses a radius under half the chord. The
   ribbon circle.two-points becomes circle.diameter with its own label and icon,
   arc.three-points is deleted because the main face is that method, and arc.start-end-radius
   is added. Two icons with their README rows, the fallback test and the inventory rows.
  Done: Both cells run and build the expected ring from typed values; the arc takes the centre
   on the side the pointer chose and a radius under half the chord is a readable error the
   draft keeps; a circle diameter field equals twice its radius; the two icons exist with rows
   and the fallback test; no cell with run: None remains for these two tools; cargo xtask ci is
   green.
  `files: crates/model/src/contour.rs, crates/ui/src/draw.rs, crates/ui/src/toolbars/spec.rs, assets/icons/contour, crates/text/src/messages.rs` — `a27016f`

- `[x]` **C3** a contour node moves in a latched mode, with its distance and angle at the cursor
  Why: Moving a corner needs the button held for the whole gesture today, and the owner wants
   the select, latch, drop grammar a native editor has. The old position is the only fixed
   reference of an edit, so the construction line and the reference axis must start there, and
   the delta needs the same field atom C1 builds for creation: length from the old position and
   angle from +X.
  Shape: A click on an unselected node selects it; a click on a selected node latches the move;
   a ghost and the reference axis and arc follow the pointer from the old position; the next
   click drops the node with one command and one undo entry; Escape restores the stored
   position. A press-and-drag on a node keeps the one-gesture move, so the latch adds a path
   rather than replacing one. The fields are the delta: length from the old position and angle
   from +X, 0 returns a parameter to the pointer. Only contour nodes: object placement and the
   grips keep their grammar. One ADR records the latched move.
  Done: select, latch and drop write one command and one revision, tested through RawInput;
   Escape after a latch leaves the document untouched; a drop without motion writes nothing;
   the construction line starts at the old position and the angle arc radius equals the
   distance moved; the fields move the node by the typed distance and angle; a press-and-drag
   still moves a node in one gesture; cargo xtask ci is green.
  `files: app/src/contour_gizmo.rs, crates/ui/src/contour_grips.rs, crates/ui/src/editor/contour.rs, app/src/document.rs` — `06c28a3`

- `[x]` **C2** every sketch tool places its point from numbers at the cursor
  Why: The drawing tools show one text label today (size_label in draw_gizmo.rs) and take only
   the pointer, so a line cannot be drawn to 600 mm at 30 degrees except by eye, and the guide
   that would show the angle does not exist. The grammar is fixed: every field carries the live
   value, one field is always focused, Tab hops, a typed number locks its parameter and
   outranks a snap, typing is never snapped, 0 returns the parameter to the pointer, Enter
   places the point with every field, and the angle is the smaller one from the nearer end of
   the X axis (0..360 typed, at most 180 shown).
  Shape: Per tool: the first point takes X and Y; a line, an arc chord and a polygon edge take
   length and angle; a rectangle takes width and height, each at the outer midpoint of its own
   side; a circle takes a radius; an arc draws its chord as a construction line and every
   segment gets the reference axis and an arc whose radius is the segment length. A fixed tool
   last point commits the figure as a click does; a polyline keeps its chain and its line/arc
   switch moves to the right-click menu, because Tab now belongs to the fields. The plate never
   covers the point being placed or the snap marker and flips at the edge of the workspace. One
   ADR records the smaller-angle rule and the typed-field grammar.
  Done: Every shipped sketch tool shows its fields; a typed length and angle place the point
   exactly and the preview follows; the angle display and its typing obey the smaller-angle
   rule, tested as a table across the four quadrants; a typed number survives a snap and a 0
   gives the parameter back; Tab, Enter and Escape are tested through RawInput; the polyline
   segment kind is switched from the context menu and Tab no longer toggles it; a fixed tool
   commits once and one undo entry; cargo xtask ci is green.
  `files: crates/ui/src/draw.rs, crates/ui/src/editor/drawing.rs, app/src/draw_gizmo.rs, app/src/document.rs, crates/ui/src/editor/ribbon.rs` — `dc33a92`

- `[x]` **C1** the point being placed shows its numbers at the cursor, and a sketch has two guide kinds
  Why: Every sketch tool needs the same two things: the number of the point under the cursor
   and a guide that shows zero and the sweep. Both exist twice today — tool_card (ADR 0119)
   plus the private NumericEntry in contour_gizmo.rs, and the paint_size label in draw_gizmo.rs
   — so a third copy would be the defect ADR 0118 names. The reference (OpenCAD Studio) puts
   the length on the segment, the angle outside an arc whose radius is the segment length, and
   a dashed axis along +X from the anchor; a pale single colour cannot pass the guides 3:1 rule
   on a light board.
  Shape: One atom in crates/ui: FieldSet owns the plates, the always-on focus, the typed locks,
   Tab, Enter, Escape and the 0 that returns a parameter to the pointer; each plate is the
   shared scrub (ADR 0092) in the tool card frame at its own anchor, so the plate at the point
   and the inspector cannot drift. One painter owns the guides: Guide::Construction (the dashed
   amber of the measured chord) and Guide::Reference (the +X axis from the anchor and the angle
   arc, radius equal to the segment length), both in screen space, the reference drawn as the
   two-stroke pair (light inside dark) and thinner than every other guide, with the theme
   accessor and the contrast test. contour_gizmo private numeric entry is replaced by the atom;
   the drawing tool keeps its label until C2 puts its plates there. Two ADRs: the field at the
   point extends 0119, the two guide kinds amend 0111.
  Done: contour_gizmo draws its number through the one atom and keeps no private copy; a
   RawInput test drives focus, Tab, typing, Enter, Escape and 0 and asserts the value, the lock
   and the plate rectangle each frame; a theme test asserts one stroke of the reference pair
   reads on the header, a panel and the workspace of every preset and that its dot is thinner
   than every guide; both ADRs are in docs/decisions and the README lists them; cargo xtask ci
   is green.
  `files: crates/ui/src/tool_card.rs, crates/ui/src/scrub.rs, crates/ui/src/theme.rs, app/src/contour_gizmo.rs, app/src/draw_gizmo.rs, docs/decisions` — `bf165a1`

- `[x]` **U99** the niche becomes a tool of its own, and fill, a shelf and a report consume the same value
  Why: The owner example: the geometry of the empty space was written for one tool, and a
   mechanism two tools need must be a tool itself (ADR 0118). Today `fill_gizmo` computes the
   niche inside the fill arm, so no other tool can ask for one and a report or the assistant
   has no way to name the space.
  Shape: One niche atom (`probe.void`) in `crates/ui/src` with its own arm, cursor, ghost and
   cancel, returning the cell from the model probe (0103, 0106, 0109); a ribbon row in the
   Furniture tab with a `Context` place and a key. Fill becomes its first consumer and reads
   the identical value, so the ghost and the entry stay one code path. A second consumer proves
   the atom: the inspector or a report row names the niche the pointer holds. No document write
   and no second probe.
  Done: The niche tool arms from the ribbon and from the fill own affordance, and both return
   the same cell for the same pointer; a test calls the atom once and asserts fill and the
   inspector see the same value; cancelling either leaves no document change; `plan/map.md`
   gains the atom row; `cargo xtask ci` is green.
  `files: app/src/fill_gizmo.rs, crates/ui/src/editor/fill.rs, crates/ui/src/toolbars/spec.rs` — `ada0639`

- `[x]` **T8** the P2 and P4 accents separate from the model and scene inks
  Why: The P2 azure accent is 7.2/8.6 Delta E from the model blue and the P4 mint accent is
   7.0/1.9 Delta E from the scene green, so the accent stops reading as chrome beside those
   glyphs, contrary to U70. The role inks are preset-independent, so the owner chose to move
   the presets' accents and keep the inks (option A, 2026-11-15).
  Shape: Option A, chosen by the owner: keep the seven role inks and move the P2 and P4 accents
   so each is at least 20 Delta E from every role ink and keeps 3:1 contrast on panel, ribbon
   and surface in both variants. Measure candidates against all seven inks including reference;
   decide the preset label and stored-name consequence (a saved settings name must keep
   loading); add the hue-distance test; update U71 and the ADR if the accent rule changes. No
   icon redraw.
  Done: The P2 and P4 accents are chosen and measured: each at least 20 Delta E from every role
   ink and at least 3:1 on panel, ribbon and surface for every preset and variant; the preset
   labels and stored names are consistent and a saved settings file still loads; the
   hue-distance test sits beside the contrast test; U71 and the ADR/docs are updated; cargo
   xtask ci is green.
  `files: crates/ui/src/theme.rs, crates/ui/src/icons.rs, plan/notes/U70.md, docs/decisions` — `a390583`

- `[x]` **T7** the rest of the icon set follows the v2 language, one tab at a time
  Why: T6 migrates the Sketch tab only; the Model, Furniture, Scene, View, Actions and Window
   icons still carry the v1 weight and footprint, so the set is half-migrated.
  Shape: Redraw one tab per commit using the T6 rules; update the README rows and the icon
   tests; no family beyond reference; keep the role inks.
  Done: Every declared icon is drawn in the v2 language; no v1 icon remains; the icon gate and
   cargo xtask ci are green; the live ribbon reads as one set.
  `files: assets/icons, crates/ui/src/icons.rs, assets/README.md` — `0a0f053`

- `[x]` **T6** the icon language v2 starts with the Sketch tab and six dimension types
  Why: The owner approved the v2 language — 24-grid, 2.25..21.75 footprint, 1.5/1.2 strokes,
   butt/miter, circle nodes r2 with a 1.15 gap, neutral view for source and control, class ink
   for the result, reference for a dimension annotation — but it lives only in a /tmp demo. The
   pipeline, the role table and the gate still describe v1, and the six dimension icons are the
   first surface that needs it.
  Shape: Add the reference role to Family and RoleRamp and to the two icon documents; move the
   gate to 2.25..21.75 and 10-40% of 20x20; raise the ribbon icon to 26 pt in a 38 px cell
   (toolbar 22 pt); redraw the Sketch tab and the six dimension images (overall, from base,
   chain, angular, radius, diameter) with the approved order, angle and gap rules. The approved
   measurements and the six arrangements are in plan/notes/T6.md. The rest of the set stays v1
   until T7.
  Done: ADR 0124 and the style guide/README record the language; the pipeline maps the seventh
   role and the gate measures the new footprint/coverage; every Sketch cell and all six
   dimension icons ship in v2; the role contrast and chosen-glyph tests pass; cargo xtask ci is
   green; the live ribbon at 100% and 200% is checked.
  `files: assets/icons, crates/ui/src/icons.rs, crates/ui/src/theme.rs, assets/README.md, assets/icons/STYLE_GUIDE.md, docs/decisions` — `58b80f6`

- `[x]` **T5** the drawing rules are a skill, and a dimension follows them
  Why: Drawings and the tools that name them — dimensions, views, sections, exports — are being
   designed from general CAD habit, so each session re-derives the GOST/ISO rules and the
   dimension icons disagree about order, the radius angle and the arrow gaps. The knowledge
   belongs in one place the next session reads.
  Shape: A `drafting` skill under `.pi/skills/drafting`: the six dimension types and their
   order, line weights, first-angle views, sections and furniture notes in two references; the
   icon grammar (source `view`, result class, dimension `reference`, node gap, witness
   extension) with the standards cited by number, not copied. `ui-design` and `draw-icon` route
   to it.
  Done: The skill and both references exist within the line budgets, `cargo xtask skills` names
   no missing path, and the six dimension types plus the baseline and radius corrections are
   written as rules a session can apply; `ui-design` and `draw-icon` name the skill; `cargo
   xtask ci` is green.
  `files: .pi/skills, .pi/skills/ui-design/SKILL.md, .pi/skills/draw-icon/SKILL.md` — `1ce501f`

- `[x]` **U98** the ruler is a transient measuring tool: two clicks, the length at the pointer and in the status bar, nothing written
  Why: The owner wants a measurement that is information, not geometry, after the SketchUp tape
   measure: the value on screen and in the status bar, several measurements in a row, each
   starting fresh. The program has no measuring atom, and a niche is measured only by the fill
   tool. ADR 0118 makes the ruler an atom — no command, no undo — and forbids a second point
   resolver or probe.
  Shape: A `measure` atom in `crates/ui/src/measure.rs` holding the first point and the current
   value; it consumes the shared snap resolver (0051) and the probe (0103) and formats lengths
   through `units`. The state machine: idle, first point, measured; a third click
   starts a new measurement rather than extending the last; Escape leaves and writes nothing.
   The length is painted at the pointer and written to the centre zone of the status bar, while
   the left zone says what to do. The ribbon gains a `sketch.measure.length` row with its icon
   in `assets/icons/contour`, a `Context` and `Always` place and a key. No command id, no
   document field, no undo entry.
  Done: A headless test clicks two snapped points and reads the value, clicks a third and
   asserts a new measurement, and presses Escape and asserts nothing was written and no
   revision moved; the status bar shows the value and the next step; the icon file, its README
   row and the ribbon cell land together; `plan/map.md` and `references/surfaces.md` gain the
   row; `cargo xtask ci` is green.
  `files: crates/ui/src, app/src/status_bar.rs, assets/icons/contour` — `08f51e4`

- `[x]` **U97** an armed tool shows its parameters at the pointer, and the inspector shows the same fields
  Why: The owner asked for both ends of one rule: the number at the cursor and the full data in
   the inspector. Today a tool has no home for its own parameters — a fill distance lives in
   the exact-distance fields, a side count in the ribbon typed defaults, a panel size in the
   inspector — so a new tool invents a fourth place. ADR 0119 makes one small card the surface
   for a tool parameters.
  Shape: A `ToolCard` surface drawn near the pointer while a tool is armed and parameterised,
   holding the shared scrub fields (0092): it appears with the arm, closes with the commit, the
   cancel or Escape, is declared to `Chrome::covers` and is one row of `HOST_OWNERS`. The
   inspector shows the same values from the same draft, and both commit through the one
   command. The exact-distance fields become the card first instance: one layout, one commit
   path, one edit scope. Typing pins the value the pointer drove and the preview follows;
   clearing the field returns it to the pointer.
  Done: A box, a fill and an extrusion show their parameters in the card and in the inspector,
   and a headless frame test finds the two never disagree; a press inside the card is chrome
   and no pick; Escape closes it and writes nothing; the card rectangle is asserted at two UI
   scales; `plan/map.md` and `references/surfaces.md` gain the surface; ADR 0119 is followed;
   `cargo xtask ci` is green.
  `files: crates/ui/src/tool_card.rs, crates/ui/src/distance.rs, app/src/document.rs` — `01c7533`

- `[x]` **U96** the keymap is a column of the inventory, so a key is data and remapping needs no refactor
  Why: `shortcuts.rs` reads `Ctrl+S`, `Ctrl+N`, `Ctrl+W`, `Ctrl+Z`, `Ctrl+Y`, `F`, `O`, `Alt+W`
   and `Ctrl+K` from a hand-written match, and the ribbon carries a second shortcut label per
   method (`shortcut_label`). Two registers mean two places to change, and a user-assignable
   key would have to replace both (owner answer: fixed defaults first, remapping later). ADR
   0117 makes the key a column of the inventory.
  Shape: Every inventory row (U94) carries its default key; `shortcuts.rs` asks the table by id
   instead of matching key codes, and the ribbon label is derived from the same row. A test
   asserts the two agree for every live method and that no key is bound twice; the guard that
   keeps a key out of a focused text field stays as it is. Remapping is not in this task: the
   table is the data a later Settings section writes.
  Done: One default key per method, read from the table by `shortcuts.rs` and by the ribbon
   label; no key is bound twice; a headless test presses each default key and asserts the same
   command runs; remapping stays planned and `plan/debt.md` gains it if it is deferred; `cargo
   xtask ci` is green.
  `files: app/src/shortcuts.rs, crates/ui/src/toolbars/spec.rs` — `d1dacb1`

- `[x]` **U95** two skills carry the interface rules to where they are needed: placing a capability and designing an operation
  Why: `ui-design` is one procedure for a surface, and it fires when a file under `crates/ui`
   is touched — after the decision that matters most, where a capability lives (ADR 0117), is
   already made. Nothing owns the operation lifecycle (arm, preview, typed number, commit,
   cancel, undo), which is where the feel of a professional editor lives, and nothing in the
   checklist asks whether a mechanism is private (ADR 0118).
  Shape: `.pi/skills/place-capability/SKILL.md` activates when a command id or a place is
   added, renamed or removed: it writes the inventory row, the places, the context, the key and
   the icon, names the atoms it consumes, and ends with the gate command.
   `.pi/skills/design-operation/SKILL.md` activates when a gesture or a mode appears: it
   produces the state machine, the feedback budget, the typed input, the cancel, the one undo
   entry, the awkward cases and the cursor, in the five-line decomposition the ui-design skill
   already uses. `ui-design` keeps the rubric and points at both; `references/checklist.md`
   gains the inventory question, the atom question and the icon question;
   `references/surfaces.md` stops being the only knowledge of places and points at the
   inventory. `AGENTS.md` §1.3 names the new skills, and `cargo xtask skills` checks their
   paths, frontmatter and line budgets.
  Done: Both skills load, each names its trigger and its output, and neither is over 200 lines;
   `AGENTS.md` §1.3 names them; the checklist carries the three new questions with an evidence
   form; `cargo xtask skills` and `cargo xtask ci` are green.
  `files: .pi/skills, AGENTS.md` — `eec5ad7`

- `[x]` **U93** the object card is reviewed against the rubric and redesigned as one reading order
  Why: The card a person reads most is 1780 lines and up to seven collapsible sections stacked
   under two other cards, so the same fields appear in two places, the first screen is mostly
   headers, and a mesh object is offered contour, figure, primitive and mesh sections of which
   at most two can apply. The owner asked for the card to be studied, the excess removed and
   the design improved; this is the one task of the pass that starts from a measurement rather
   than from a bug.
  Shape: First the audit the ui-design skill orders: a brief in five lines, the inventory of
  every section and field with the node kinds that can show it, and three options with their
  cost in code and in learned conventions. Then the chosen shape — most likely one summary
  band (kind, size, material, one warning chip), only the fields the selected node can use,
  the modes (mesh edit, contour edit) as one row of actions rather than four collapsible
  sections, and a fold state remembered per node kind. Every number stays the shared scrub
  field, every mutation stays a command, nothing new enters the document; a removed section or
  a changed reading order is a break the owner approves and ADR 0116 records. The measurement
  and the rejected options go to `plan/notes/U93.md`.
  Done: The audit and the options are in `plan/notes/U93.md`; the card draws no section that
  cannot apply to the selected node and no field twice on one screen; a headless test opens a
  panel, an object and a product frame and asserts the sections drawn for each; an offscreen
  shot of the three cards in both themes is looked at; ADR 0116 is written when a break ships;
  `cargo xtask ci` is green.
  `files: crates/ui/src/object_card.rs, crates/ui/src/editor/cards.rs, crates/text/src/messages.rs, app/src/ui_shots.rs` — `43ef744`

- `[x]` **U92** a right click opens the actions of the node under the pointer, from one list the tree and the viewport share
  Why: The tree row menu is the only context menu in the program: a right click in the viewport
   draws nothing, so the actions a selected object has are two or three clicks away in the
   tree, and the tree's own list is built inside an 850-line file. The owner asked for context
   menus that carry the actions of the object under the pointer.
  Shape: One module builds the action list for a node kind — a panel, an object, a product
  container, a group, a camera or a light, the root and empty space — from the command
  registry and the editor's flags, each entry a command id, its label message, its enabled
  check and the reason it cannot run. The list is the capability inventory (U94) filtered
  by the node kind and the `Context` flag, not a list this module writes, so U94 is taken
  before this task and the three orphans are placed there. The row menu and a new popup in the
  viewport draw that list, so an entry cannot exist in one and not the other; the popup is
  anchored at the pointer, closes on Escape and on an outside click, and is declared to
  `Chrome::covers`, so a press on it is chrome and never a pick. The viewport reads a right
  *click* (press and release within a few points) and leaves the right *drag* to the camera
  pan it already owns. The new module is one row of `HOST_OWNERS` in
  `xtask/src/ui_rules.rs`. ADR 0115 records the click-versus-drag split and the one-list rule.
  Done: Right-clicking a panel, a group, a camera and empty space each opens the list that
   object owns, with the same entries the tree shows for it; right-dragging still pans and
   opens nothing; a headless frame test right-clicks a panel and asserts the menu's rectangle
   and its first entry, and that the press changed no document revision; `plan/map.md` and the
   ui-design skill's `references/surfaces.md` gain the surface; `cargo xtask ci` is green.
  `files: crates/ui/src/scene_tree.rs, crates/ui/src/lib.rs, app/src/document.rs` — `32a39fb`

- `[x]` **U91** the snap toggle leaves View › Display for a group of its own captioned Snaps
  Why: The grid-snap toggle sits under View › Display among style, contours, shadows and
   section switches, so the one control that changes how a click behaves is filed with the ones
   that change how the scene looks. The owner asked for the caption «Привязки»; a group of its
   own is the smallest change that says where a snap lives, and it gives the endpoint, axis and
   object snaps a home.
  Shape: The map gains a `view.snaps` group (label `GroupSnaps`, «Привязки») holding the grid
   snap as `view.snaps.grid` with its `G` key and hint unchanged; `view.display` keeps its
   style, contour, shadow and section tools. The message table gains `GroupSnaps` in both
   languages, the ids stay namespaced by their group, and the spec's uniqueness and live-group
   tests cover the new row. No new dependency and no document change.
  Done: The View tab shows a group captioned «Привязки» with the grid-snap cell and a Display
   group without it; every id is unique and namespaced; the `G` key still toggles the snap;
   `cargo xtask ci` is green.
  `files: crates/ui/src/toolbars/spec.rs, crates/text/src/messages.rs` — `d73bb1d`

- `[x]` **P15** the plan tool teaches its grammar instead of refusing it
  Why: Measured over the six tasks that carry a log: the plan tool cost ~16 of ~119 minutes, in
   four of the six tasks, and every minute was a refusal that did not say what it wanted. U88
   spent 7 minutes and four attempts on ## Where we are, because the refusal prints the result
   (94 lines, over the 70-line budget) and not the cause (the body re-wraps at PROSE_WIDTH, so
   every submit grows); derive dry-run prints a diff and no line count. Four close refusals in
   four tasks were the same Nothing is scheduled rule, which the tool can write itself when ##
   Now is empty. Three sessions typed take then start because take leaves state=idle and start
   refuses a task outside the order. Two accepted gaps in plan/debt.md take minutes from every
   session: no verb updates a running session's own now:/resume:, and --field accepts a label
   the entry does not have.
  Shape: One decision, one commit: the plan tool teaches its grammar instead of refusing it.
   validate: the budget refusal names the wrap width beside the count, and state set prints
   candidate lines, budget and width under --dry-run. write: task start <ID> takes a head of ##
   Next as well as the current task, so take and start collapse into one verb for the common
   case and take stays for the top of a running order; task close writes the Nothing is
   scheduled paragraph itself when ## Now is empty and --next is absent. A verb that writes a
   running session's now: and resume: beside step, and --field refusing a label outside
   ENTRY_LABELS instead of appending it. What is not in scope: no change to any rule the gate
   enforces, only to what it says and to which verbs make a refused sequence unnecessary; no
   new plan file.
  Done: A test per sentence: the budget refusal names the width, --dry-run prints the three
   numbers, task start takes a ## Next head, task close without --next is legal when ## Now is
   empty, a running session updates now: with the new verb, and --field on an unknown label is
   refused; the two matching plan/debt.md entries are deleted in the same change; cargo xtask
   ci is green.
  `files: state-contract/src/cli/write.rs, state-contract/src/cli/mod.rs, state-contract/src/edit.rs, state-contract/src/validate.rs` — `355c353`

- `[x]` **P14** an entry's Done names the rule and the session reads the skill the route names
  Why: Measured over the six tasks that carry a log (U88, U89, U90, U94, X41, X42; ~119 min):
   62 of those minutes went into one feature built in three passes and 22 of them were repair.
   Both repairs (X41, X42) blame the same two mechanisms — a Done clause that asserted the
   implementation instead of the rule, and a session that read the entry and the code but never
   the skill AGENTS.md 1.3 routes it to — and that route already held the answer in both cases.
   The log itself is the third defect: dead-end is listed as a phase and is also inside
   read/test/edit, so U88's shares sum to 103 percent and U89's to 128; U88 guessed four
   timestamps and wrote them out of order; no log records the start of the session or which
   turn came from the owner.
  Shape: Three prompt files, no Rust. plan-task: Done becomes the tests that would fail if the
   rule were broken, at the surface where a person meets it, replacing the tests that would
   fail before the change; Shape may name a command id only with what its parameters accept,
   otherwise it names the outcome. next-task: the Start step reads the routed skill before the
   first edit (the design skill for anything under crates/ui or the app chrome), replacing the
   sentence that names only the notes and the ADRs; and the log loses its HH:MM stamp, which
   cost a date call per line and produced the format's only lie, keeping the +m cost that
   cannot be guessed. The log gains an attribute form for dead-end, a first line +0 start, the
   owner phase and test red-mine | red-tree. time-review says five parts where it lists five.
   What is not in scope: no new phase vocabulary beyond these, no scraper or metrics tool (six
   tasks are not a series), no rewrite of the 73 notes that predate the format.
  Done: All four prompt files carry the new wording and cargo xtask skills is green; plan-task
   turns a defect into an entry with a Done that could fail (checked against the X41
   mechanism), and next-task names the design skill in its first section (checked against the
   X42 mechanism); the log format names no clock command, so a session needs no date call to
   keep it; time-review lists five parts under the word five; the plan gate is green.
  `files: .pi/prompts/plan-task.md, .pi/prompts/next-task.md, .pi/prompts/time-review.md, .pi/prompts/fix.md` — `f43eb48`

- `[x]` **U94** the capability inventory is one table of places, and a gate refuses an orphan command
  Why: Measured 2026-11-14: 56 command ids (the count the registry test asserts), three of which
  (`CONTOUR_CREATE_ID`, `NODE_ORIGIN_REBASE_ID`, `NODE_PROPERTY_SET_MANY_ID`) are named only
  inside `crates/engine`; the ribbon map holds 29 live methods and 62 planned rows; the palette
  builds parameters for twelve ids and refuses the rest. Nothing checks that a command has a
  home, so every new surface decides its own list and the owner rule — every feature has a
  representation, the next tool is under the hand — is kept by memory alone (ADR 0117).
  Shape: A new `crates/ui/src/inventory.rs` holds one const table keyed by id: the places
   (`Ribbon`, `Context`, `ToolCard`, `Palette`, `Card`, `Api`), `Context` or `Always`, the
   default key, the icon and the label `Message`. The ribbon, the palette and the planned
   context menu (U92) read it instead of declaring their own lists; `params_for` stays the
   parameter builder, but each id it can run gets a row. `cargo xtask ui-rules` gains the
   coverage check: a registered command with no row, a row naming an unknown id, message, icon
   or surface, a live row without art and one id with two labels or keys all fail, while one
   icon file shared by two unrelated actions is printed for review. The three orphans are
   placed or declared `Api` with the reason. The audit that seeds the table — where each of the
   56 commands lives today — goes to `plan/notes/U94.md`. U92 and U91 are taken after this
   task, so both filter the table instead of writing a fourth list.
  Done: `cargo xtask ui-rules` fails on a command with no row and passes on the tree; every
   live ribbon row names an icon file and a message; the three orphans have a place or an `Api`
   reason; a test adds a fake command and asserts the check names it; `plan/map.md` gains the
   module row; `cargo xtask ci` is green.
  `files: crates/ui/src, xtask/src/ui_rules.rs, crates/engine/src/commands.rs` — `633442f`

- `[x]` **U90** the Furniture tab loses the loose Panel cell and offers a panel by contour instead
  Why: `furniture.panels.panel` creates a panel from a fixed size in a card, outside any
   product — the pre-frame way of making a board; the product's post and shelf cells make a
   board where a niche has measured one, and the approved map already holds
   `furniture.panels.contour` («Panel by contour») as planned. The owner asked for the old cell
   and its path to go rather than stay as a second way to do the same thing, and the contour
   cell is what fills the gap.
  Shape: Delete the cell, `ToolKind::Panel`, `ToolAction::CreatePanel`, `Editor::create_panel`
   and the ribbon fields only it read; `panel.create` stays, because fill, the palette and the
   contour cell use it. Promote `furniture.panels.contour` to a live cell that arms a ring
   drawn in the work plane and dispatches `panel.contour.create` when the draft closes, reusing
   the drawing draft and the envelope the panel card already has; if the armed drawing cannot
   land in the same change, the task keeps the cell planned and says so in `plan/notes/U90.md`
   instead of shipping a second dead cell. The live-cell test, the palette entry and
   `plan/map.md` follow. Removing an affordance is a break the owner approved, recorded in ADR
   0114.
  Done: The Furniture tab draws *Product frame*, *Post*, *Shelf* and *Panel by contour*; no
   ribbon path reaches `ToolKind::Panel`; no test or spec mentions the removed id; a frame test
   draws a ring with the contour cell into an open product and finds one panel whose outline is
   that ring; ADR 0114 is written; `cargo xtask ci` is green.
  `files: crates/ui/src/toolbars/spec.rs, crates/ui/src/editor/creation.rs, crates/ui/src/toolbars/ready.rs` — `4d83409`

- `[x]` **U89** an open group or product draws its corner brackets, so the open level reads in the viewport
  Why: An open container and a closed one look identical over the scene: only the tree says
   which level is open, and once a click inside an open frame selects a part (X38) that
   difference decides what the next click does. The owner asked for small brackets at the
   corners — an orientation cue and a statement that the level is open — not a wireframe, which
   would fight the form edges the renderer already draws.
  Shape: `scene_build` already computes a `SubtreeBounds` per container in
   `Evaluation::collect`; the shell collects the bounds of `editor.open` plus
   `session.active_product()`, projects the eight corners with the view camera and paints, per
   corner, three short arms along the box's own edges, each arm a fraction (about a fifth,
   clamped to 6..=18 pt) of the shortest projected edge, in `theme::helper()` at the bracket
   width (U83). The paint is screen space on `Order::Middle` with the viewport's clip rect,
   after the image and before the gizmos, so no render pass changes. A closed container, a
   hidden one and a product that is not open draw nothing; the brackets are view state and no
   revision moves.
  Done: Headless geometry tests on a fixed camera pin the eight corner points and the arm
   length at two zoom levels; a frame test opens a group and counts exactly eight brackets,
   closes it and counts none, and the same for an open product; the ink is `theme::helper()`;
   `plan/map.md` gains the row; `cargo xtask ci` is green.
  `files: app/src/open_frame.rs, app/src/scene_build.rs, app/src/document.rs, crates/ui/src/editor/selection.rs, app/src/frame_tests.rs` — `d231f22`

- `[x]` **X42** the work-area guide and pointer sit under the chrome, and expertise challenges a brief before code
  Why: The square and the crosshair are work-area paint, but they still sit on Order::Tooltip,
   so the crosshair crosses the side cards and the pointer can paint over their edge. The owner
   chose A: move both under the chrome instead of clipping around it. The same exchange asked
   for a standing instruction: the agent's domain and UI/UX expertise must challenge a brief
   that contradicts it, with one question before the tree is touched.
  Shape: Put the work cursor's layer on Order::Background, painted after the scene image and
   its gizmos, so every Middle/Foreground surface covers it. Keep the scene clip and the
   pointer-only-on-scene rule. Add ADR 0123 for the layer. Replace the 'Ask when unsure' bullet
   of AGENTS.md 8 with 'Expertise leads, the owner decides', and add the same z-order clause to
   the UI skill's floating-surface bullet without growing the instruction by a line.
  Done: The layer test that says the square and crosshair are Background fails today and passes
   after; the offscreen shots in both themes show the crosshair interrupted by the side cards
   and the square over the scene; the AGENTS bullet names expertise before execution; cargo
   xtask ci and cargo xtask docs are green with ADR 0123.
  `files: app/src/work_cursor.rs, app/src/frame_tests.rs, AGENTS.md, .pi/skills/ui-design/SKILL.md, docs/decisions` — `063ad6a`

- `[x]` **X41** the custom pointer belongs to the work area and every system element keeps the system cursor
  Why: The owner's rule is the one U88 started from and X40 lost: the custom square belongs to
   the work area only. Over a panel, a widget, a text field or a resizing border the system
   cursor is the affordance, and a menu keeps it too. X40 read the owner's 'everything but
   menus' literally and moved the square onto the panels and the floating cluster; its Shape
   said 'every top layer that is not Foreground' and its Done asserted the square over a panel
   and the cluster, so the gate proved the wrong rule. The owner's instruction was wrong too,
   but the session did not raise the conflict with U88's 'a panel keeps the arrow' or with the
   system icons a panel needs.
  Shape: The shell paints the square only when the pointer is inside the scene rectangle, the
   top layer at the pointer is Background, the corner orientation widget is not under it and no
   widget asked for an icon of its own. The square and crosshair are clipped to the scene
   rectangle; every panel, floating surface, text field, resizing divider and menu keeps the
   system cursor. The two-tone outline and the layer stay. ADR 0122 supersedes 0121's scope and
   keeps its outline; the UI skill gains the surface rule in the floating-surface bullet.
  Done: A test that fails today asserts that the pointer over the left panel is Default with no
   square, and the same over the floating cluster, the corner orientation widget and a
   split-view border; a text field keeps its I-beam; the scene and an armed contour/primitive
   still hide the arrow and draw the square; the product card keeps the arrow; the offscreen
   shot points into the scene and shows the two-tone square in both themes; cargo xtask ci and
   cargo xtask docs are green with ADR 0122.
  `files: app/src/work_cursor.rs, app/src/main.rs, app/src/document.rs, app/src/frame_tests.rs, docs/decisions, .pi/skills/ui-design/SKILL.md` — `d7c26d9`

- `[x]` **X40** the work cursor is the shell's pointer everywhere but a menu, and its two-tone outline shows on any surface
  Why: U88 made the square the scene's fallback and let each gesture keep an OS icon, so a
   contour mode showed an arrow and an armed primitive a crosshair; it painted the square
   inside the viewport on the scene layer, so the floating cluster covered it, and a modal
   drawn above it left no pointer at all; one amber ink vanished on a light board. The owner
   found this in a live session, while the headless geometry tests U88 passed asserted only the
   square's rectangle and the icon in two states.
  Shape: Move WorkCursor out of document.rs into a shell module. The frame resets
   CursorIcon::Default, draws every surface, then paints the square on Order::Tooltip at the
   pointer unless the top layer there is Foreground (a menu, a popup, a modal) or a widget
   asked for its own icon (a text field, a divider, a scrub). The viewport keeps only the
   divider's resize icon: the owned_cursor chain and the tools' cursor methods go. The square,
   dot and crosshair are a 3 pt dark and 1 pt light pair from theme.rs; the square clips to the
   window, the crosshair to the scene rectangle.
  Done: Headless tests assert the icon is None and the square is centred over the scene with a
   contour tool, an armed primitive and a box; over the bottom cluster and a panel; the arrow
   returns and no square is drawn over an open menu, popup or modal (the product card); a text
   field and a divider keep their own icons; the two outline inks differ and sit at opposite
   ends of the brightness range; an offscreen shot in both themes with the pointer over the
   bottom cluster shows the square above it; cargo xtask ci and cargo xtask docs are green with
   the new ADR listed.
  `files: app/src, app/src/document.rs, crates/ui/src/theme.rs, app/src/frame_tests.rs, docs/decisions` — `6fe7481`

- `[x]` **U88** the viewport draws its own work cursor, sized in settings, with an optional full crosshair
  Why: The OS arrow hides the point a click lands on and reads as a pointer to buttons rather
   than to geometry; a small square with a centre dot says this is the point, and a full
   crosshair lets a person line up two boards across a view. The owner asked for the square, a
   size that is a setting with limits, and the crosshair as an option. A custom bitmap cursor
   is not available through eframe 0.37 (`egui::CustomCursorImage` is web-only in the native
   backend), so the shell draws the cursor itself.
  Shape: A `PointerSettings { cursor_size: u32, crosshair: bool }` section in
   `crates/ui/src/settings.rs` (limits 6..=32 pt) with a scrub field and a switch in Settings ›
   View. While the pointer is over the active scene the shell sets `CursorIcon::None` and
   paints, on `Order::Middle` over the image and under the chrome, a square of `cursor_size`
   points centred on the pointer with a 1 pt outline and a 2 pt centre dot in the helper ink
   (U83), plus, when `crosshair` is on, one 1 pt hairline across the whole viewport width and
   height. A gesture that owns its own cursor (grab, resize, divider, scrub) keeps the OS icon
   and the square is not painted; the paint is chrome, so it takes no click, and it never
   enters the document.
  Done: Headless tests assert the OS cursor is `None` exactly while the pointer is over the
   scene and `Default` over a panel, that the square is centred on the pointer at the minimum
   and the maximum size, and that the crosshair spans the viewport; settings round-trip clamps
   2 to 6 and 64 to 32; an offscreen shot in both themes shows the square and the crosshair
   (the eye check this task names); `cargo xtask ci` is green.
  `files: app/src/document.rs, crates/ui/src/settings.rs, app/src/main.rs` — `b3a6d40`

- `[x]` **U87** the transform mode can be off, and Select is the state a window opens in
  Why: One of the two gizmos is always up, so a person who only wants to look, pick and read
   works with handles they did not ask for, and a stray press on an axis moves the cabinet. The
   owner asked for the third state and for Select as the default, which is what a professional
   editor opens in.
  Shape: `TransformMode` gains `Select`, the shell defaults to it, and the status bar draws the
   three as one segmented control. `document.rs` draws and updates a gizmo only in `Move` and
   `Rotate`; in `Select` a click selects, shift adds, a double click still enters a level, and
   a press where a handle would be does nothing. The ribbon's two cells stay pressed only while
   the matching mode is on. The mode stays view state, per run, with no undo entry and no
   `.fcs` field. A default a user meets on launch is an owner-visible break, so ADR 0113
   records it.
  Done: A fresh window draws no handles and a click selects; `Move` and `Rotate` each draw
   their own gizmo and nothing else; a headless frame test asserts no handle consumes the click
   in `Select`; the status bar control changes the mode; ADR 0113 is written; `cargo xtask ci`
   is green.
  `files: app/src/main.rs, app/src/status_bar.rs, app/src/document.rs` — `5d08a7d`

- `[x]` **U86** the transform gizmos are smaller and their size is a setting
  Why: The translate handles are 84 pt (`gizmo_math::HANDLE_LENGTH`) and the rotate rings are 9
   % of the camera distance (`rotate_gizmo::RING_RADIUS_FACTOR`), so on a small part the gizmo
   is larger than the part and covers the face the person is judging and the distances the drag
   measures. A hand that works at 4K and a hand at 1080p want different sizes, so the number
   belongs in Settings › View rather than in a constant.
  Shape: A `GizmoSettings { handle_points: u32, ring_percent: u32 }` section in
   `crates/ui/src/settings.rs` with limits (`MIN`/`MAX_HANDLE_POINTS`,
   `MIN`/`MAX_RING_PERCENT`), a default well below today's 84 pt and 9 %, and a scrub field for
   each, clamped on read and repaired like `roll_step_degrees`. `paint_axis_handles` and
   `hit_axis` take the handle length from the caller so one value serves drawing and picking,
   `rotate_gizmo` takes its radius factor the same way, and the exact-distance fields follow
   the anchor. The shell hands the resolved settings to every tab the way it hands
   `ViewportSettings`; nothing enters the document.
  Done: Both gizmos are visibly smaller at the default and scale with the two fields;
   `settings.json` round-trips, clamps 8 and 400, and repairs a broken value instead of costing
   the file; a headless test drags an axis at the minimum and at the maximum handle length and
   the hit radius follows; no document revision moves when the size changes; an offscreen shot
   shows the small and the large gizmo; `cargo xtask ci` is green.
  `files: app/src/gizmo_math.rs, app/src/rotate_gizmo.rs, crates/ui/src/settings.rs` — `115d4f2`

- `[x]` **U85** the Delete key removes the whole selection behind one question
  Why: Shift-click builds a multi-selection but nothing deletes it: the tree's row menu removes
   one node at a time, so a keyboard user cannot remove what they selected, and looping
   `node.delete` leaves one undo entry per node. The owner asked for the whole set at once,
   with a confirmation when the key does it.
  Shape: A new `node.delete.many` in `crates/engine/src/node_cmds.rs` takes `{ nodes: Vec<Id>
   }`, is enabled when at least one node exists, skips a node whose ancestor is also in the
   list, removes the rest and returns one changed outcome, so the session records one undo
   entry; the registry and its tests gain it. `Del` is read in `shortcuts.rs` only with no text
   field focused and no modal up, and dispatches it for `editor.selected_nodes()`: one node
   deletes at once because undo covers it, two or more open the question host `file_menu.rs`
   already owns (`ConfirmClose`) with the count and *Delete*/*Cancel*, Escape cancelling. A
   locked node refuses the whole operation with the existing `locked_command_refusal` sentence.
   ADR 0112 records when a destructive key asks and when undo is enough.
  Done: Tests cover one node, three nodes where one contains another, a locked node and undo
   restoring all of them in one step; a headless frame test presses Del over two selected nodes
   and asserts one question with no document change until *Delete*; the label and the question
   are message ids; ADR 0112 is written; `cargo xtask ci` is green.
  `files: crates/engine/src/node_cmds.rs, crates/engine/src/commands.rs, crates/model/src/project/node_cmds.rs, app/src/shortcuts.rs, app/src/document.rs, app/src/file_menu.rs, app/src/main.rs, app/src/frame_tests.rs, crates/ui/src/palette.rs, crates/text/src/messages.rs` — `4586041`

- `[x]` **U84** the method list is one flat list of names: the section captions go
  Why: The owner asked for the captions to go: a «Build» or «Tangents» heading over one or two
   rows is a second line to read, it makes a small menu look like a form, and the row's own
   name already says how the figure is built. They exist only inside the ribbon's variant list
   (U67, U74) and are the only place a method is grouped.
  Shape: Delete `Method::section` and `VariantSpec::section` from `toolbars/spec.rs` and the
   section inheritance in `ToolSpec::default_method`, the `CAPTION_HEIGHT` constant and the
   caption drawing from `toolbars/list.rs`, and the three `Section*` messages from
   `crates/text`. The rows keep the order the map declares, so the list is the header plus one
   row per method; a test asserts the drawn order equals the declared order and that a list's
   height is `HEADER_HEIGHT` plus rows times `ROW_HEIGHT`. `plan/map.md`'s ribbon row stops
   naming captions.
  Done: No caption is drawn for any tool; the circle's list is four rows of names; no
   `Section*` message remains in `crates/text`; the list-height test passes; `cargo xtask ci`
   is green.
  `files: crates/ui/src/toolbars/spec.rs, crates/ui/src/toolbars/list.rs, crates/text/src/messages.rs` — `7d378bd`

- `[x]` **K4** the package learns sheets and money once the catalogue carries stock sizes and prices
  Why: Version 1 of the package carries areas and stock groups but no per-sheet plan and no
   money, because the catalogue stores only nominal thickness and colour: sheet dimensions and
   prices do not exist yet. A cutting list per sheet and a purchase price cannot be invented in
   the writer.
  Shape: The catalogue grows sheet sizes, a stock group and an optional price in integer minor
   units; the exporter adds the additive columns and declares kerf and trim in the manifest
   rules block. The package major version does not move.
  Done: A package carries a per-sheet cutting plan for one material and a price per line; the
   columns are additive; the golden file records them; cargo xtask ci is green.
  now: export: the parts price, the sheets table and the manifest rules and money blocks
  `files: crates/export/src/rows.rs,crates/catalog/src/view.rs` — `2a634da`

- `[x]` **K3** the order package is written from a command line, without opening a window
  Why: A package is useless if producing it needs a window and a person. The report pipeline
   runs over saved files, and the assistant milestone already needs a headless job over a
   project, so the exporter has to be reachable from a command line in the same binary.
  Shape: furnicraft export <scene.fcs> --out <dir> [--format bundle|single] [--no-timestamp]:
   the subcommand is handled before the window starts, prints one line per written table, and
   exits non-zero with a readable message on a bad path, an unreadable scene or an unknown
   format. No second binary, no new dependency.
  Done: A CLI test writes a package from a fixture and checks its manifest and one table; no
   window opens; the help text names the flags; cargo xtask ci is green.
  `files: app/src/main.rs, app/Cargo.toml` — `39ae4c3`

- `[x]` **K2** the order package writer: one manifest and ten flat tables other programs read
  Why: The reason for the whole discussion: reports, drawings and CNC are written outside our
   process, possibly in Python, and neither the document JSON nor the internal database is a
   contract they can rely on (ADR 0095). The package is that contract, and the class traits,
   the product envelope and the exact contours only pay off when they travel with it. It
   follows the product entity (N1) because its products table is the envelope plus product_id,
   and the classes snapshot carries mount and fill.
  Shape: A new crate crates/export at layer 3, registered in the layer map and PROJECT.md, with
   one column table as the only source for the manifest, the JSONL writer and the CSV copies.
   Tables: products, nodes, parts, banding, contours, facades, fittings, machining, materials,
   classes, properties; integer micrometres, millidegrees, square millimetres and
   scaled-integer rotation, no floats. Products carry the authored envelope plus the derived
   content bounds; parts carry product_id, measured sizes, area, banding totals; contours hand
   over the stored segments and arcs without recomputation; the manifest carries the optional
   order number and version. The package embeds the catalogue rows the order uses and the class
   rows it references, so it is self-contained. Ordering by key and no timestamp in the tables
   make one revision produce byte-identical output.
  Done: A golden package from the fixture scene; two exports of one revision are identical; the
   manifest column list equals the writer table and each CSV copy carries exactly those
   columns; an order with two cabinets groups correctly by product_id; cargo xtask layers and
   cargo xtask ci are green.
  `files: Cargo.toml, xtask/src/main.rs, PROJECT.md, AGENTS.md, crates/export, docs/domain/order-export.md, plan/map.md, plan/rename.md` — `b0d1d2f`

- `[x]` **X39** the inspector's last row hides under the horizontal scroller, and the tree scrolls by a different route
  Why: Observation: the right panel's content ends flush with the panel's rounded bottom edge
   and the horizontal scrollbar the inspector needs crosses the last card, so the bottom reads
   as cut off; the left tree uses its own vertical `ScrollArea` and its own margins, so the two
   panels do not agree. Expected: both panels keep the same air at the bottom as at the sides,
   the last row clears the scrollbar, and one helper draws both bodies. Suspected cause:
   `scroll_body` bounds the body to the panel's inner width but reserves nothing at the bottom,
   and `main.rs` gives the tree a plain `ScrollArea::vertical` instead of that helper.
  Shape: `scroll_body` becomes the one scroller of both panels (the tree's private `ScrollArea`
   goes), with shrinking off, the panel's side inset and a bottom inset of one step plus the
   scrollbar's own height reserved, so the last row can always be scrolled clear of it.
   `panel_rect` keeps its geometry; a golden pins the inner content rectangle.
  Done: A headless test measures the inner content rectangle of both panels and asserts the
   bottom inset is at least the side inset plus the scrollbar height; an offscreen shot of the
   longest card and the deepest tree shows no clipped row in either theme; `cargo xtask ci` is
   green.
  `files: app/src/side_panels.rs, app/src/main.rs` — `09f4c02`

- `[x]` **X38** inside an open product a click selects the whole product instead of the part under the pointer
  Why: Observation: with a product opened by a double click, every click in the viewport
   selects the product, while the tree selects and highlights the part under the pointer; an
   open group already behaves correctly. Expected: an open level exposes its children to the
   click, so a click lands on the part, a double click enters one level further and Escape
   leaves. Suspected cause: the open product is `Session::active_product`, view state separate
   from `Editor.open`, and `target::resolve_viewport_pick` reads only the open set, so the walk
   up from the hit node stops at the product container.
  Shape: The rule takes the open product too — one argument to `resolve_viewport_pick`, or the
   editor folds it into the set it passes — so a closed product still picks as one object and
   an open one exposes its parts. The rule keeps its shape: a document id in, a document id or
   `None` out, no mutation.
  Done: A unit test on `resolve_viewport_pick` with an open product returns the part and with a
   closed one the product; a frame test opens the fixture product, clicks a panel and asserts
   the selection and the status bar name the part; `plan/map.md`'s picking row stops claiming a
   click inside a product picks the product; `cargo xtask ci` is green.
  `files: crates/ui/src/target.rs, crates/ui/src/editor/selection.rs, app/src/document.rs` — `cbb6a8b`

- `[x]` **X37** an open method list owns the pointer only across part of its own rectangle
  Why: Observation: with a drawing tool armed, the pointer over an open method list keeps the
   list's cursor across a row's glyph and name, but the tool cursor comes back over the
   right-hand part of the row, where the key label and the pin sit, although the whole 298 pt
   popup is the list. Expected: the popup owns the pointer across its whole width and height —
   header, rows, key column and pin — and the tool cursor belongs to the viewport, never to a
   surface drawn over it. Suspected cause: nothing claims the cursor for the popup's own
   rectangle, so the cursor over it is decided by whichever surface wrote last, and the key
   label and the reserved pin column fall back to what the viewport wrote for the frame.
  Shape: One place decides the cursor for the frame: the list claims its own cursor while the
   pointer is inside the popup rectangle (one rectangle, read from the popup's response, not
   per row), and the viewport reads the chrome before it writes a tool cursor. A headless test
   drives `RawInput` with the pointer at four positions across the open list — the header, the
   name, the key and the pin — asserts one cursor for all four, and asserts the armed tool's
   cursor returns on the frame the list closes.
  Done: The whole open list shows one cursor and the frame after it closes shows the tool's;
   the test fails before the change and passes after; `cargo xtask ci` is green.
  `files: crates/ui/src/toolbars/list.rs, app/src/document.rs` — `caf5f08`

- `[x]` **X36** a split ribbon cell squeezes its main face to 24 pt, so the glyph reads as cut off
  Why: Observation: a cell is `RIBBON_CELL_WIDTH` (34) x `RIBBON_ROW_HEIGHT` (30), and a tool
   with methods splits it into a 24 pt main face and a 10 pt caret (`RIBBON_CARET_WIDTH`), so a
   22 pt glyph sits 1 pt from each edge and the face reads as cut off beside every plain cell.
   Expected: the face of a tool with methods is a full cell, exactly like a tool without one,
   and the caret is added to its right. Suspected cause: `ribbon_split_cell` is handed
   `RIBBON_CELL_WIDTH` and subtracts the caret from it, and `icons.rs`'s own anatomy test
   asserts the 24 pt face.
  Shape: The split cell takes `RIBBON_CELL_WIDTH + RIBBON_CARET_WIDTH`, keeps the main face at
   the full cell and puts the caret outside it, so one row of cells keeps one glyph size and
   one rhythm; the anatomy test, the width assertion and the ribbon's group columns follow. The
   caret stays 10 pt, so its target is unchanged.
  Done: A split cell's main face measures `RIBBON_CELL_WIDTH` and its caret
   `RIBBON_CARET_WIDTH`, the two touch, the anatomy tests assert the new sizes, a row of mixed
   plain and split cells reads as one rhythm in an offscreen shot under `target/ui-shots`, and
   `cargo xtask ci` is green.
  `files: crates/ui/src/icons.rs, crates/ui/src/toolbars.rs, crates/ui/src/theme.rs` — `55f372b`

- `[x]` **U83** the program's own guides get one ink and one stroke: the helper ink
  Why: The corner brackets of an open level (U89) and the viewport's own cursor (U88) are the
  first things Z3L draws to help rather than to show the furniture, and the owner asked
  for the colour and thickness rule before more helper geometry arrives. A guide whose colour
  is a literal in a feature module is the defect `cargo xtask ui-rules` exists to stop (ADR
  0063, 0089), and a guide that disappears into the light theme is worse than no guide.
  Shape: `theme::helper()` returns the ink — a warm amber, mixed from the palette so it keeps
   its contrast in both variants of all three presets — and `theme::HELPER_STROKE` the rest
   width; a test pins the contrast against `surface`, `panel` and the viewport background
   (`scene::SceneColors`) at 3:1 or better and asserts the ink is never the accent, the danger
   colour or the selection colour. `scene::SceneColors` carries the same ink for a guide the
   frame draws, resolved once per frame the way the shell resolves it today. The widths are one
   rule: 1 pt for a full-viewport crosshair, 1.5 pt for a bracket at rest, 2 pt for the bracket
   that marks the open level. ADR 0111 records the ink, the widths and the rule that a guide is
   screen space and never document data.
  Done: The ink and the widths exist in `theme.rs`, the contrast test passes in both variants
   of all three presets, ADR 0111 is written and listed in `docs/decisions/README.md`, `cargo
   xtask ui-rules` and `cargo xtask plan` are green, and `plan/map.md` names the ink's home.
  `files: crates/ui/src/theme.rs, crates/scene/src/lib.rs, docs/decisions` — `2fad7f3`

- `[x]` **N16** a changed bevel angle rebuilds the panel body
  Why: The mesh cache's panel inputs compared the outline, size, machining and banding but not
   the end bevels, so a bevel angle change bumped the revision and the evaluator still returned
   the cached body.
  Done: PanelInputs records and compares the bevels, and a test changes an angle and asserts
   the body is rebuilt.
  `files: crates/mesh/src/lib.rs` — `933416a`

- `[x]` **N15** a shaped fill starts its ring at the panel's zero corner
  Why: The niche returns the section in its own angular order, so a shaped panel's first corner
   was not its zero corner; on a board turned about its length axis it sat at the far end and
   read as a second half-turn.
  Done: The ring and its bevels rotate together until the zero corner leads; a test on a turned
   shape asserts vertex 1 is the panel's zero.
  `files: crates/model/src/project/fill.rs` — `93ce0ce`

- `[x]` **N13** the fill cell has one panel kind and a visible build method
  Why: The owner reports that the empty-space tool's menu reads like a choice between two
   panels: the Shape row has no icon and, after picking it, the cell keeps showing the pinned
   Fit, so the choice looks like it did not take. He asks for one panel whose build method
   lives in a secondary menu, with a visible selected state.
  Shape: Keep one cell per panel kind (post, shelf). Put both build methods under a 'Build
   method' caption in the cell's own method list, give the shape row the polygon glyph, and
   always draw the tool's glyph on the cell face so the mode never becomes a second panel.
   While a mode is armed the face shows that method, pressed, with its own hint and its own
   action (a second click drops the tool); the pinned row keeps marking the workspace default.
   Rename the rows 'Largest rectangle' and 'Niche shape' / 'Наибольший прямоугольник' and 'По
   форме ниши'. Record the decision in an ADR.
  Done: Tests: both fill methods carry a glyph and the build caption; the open list draws the
   caption and both rows; the armed shape is shown on the cell while Fit is pinned, keeps the
   post glyph and its click toggles the armed mode; the face keeps the tool glyph for both
   rows; the existing pin and language tests pass; cargo xtask ci is green.
  `files: crates/ui/src/toolbars/spec.rs,crates/ui/src/toolbars.rs,crates/ui/src/toolbars/ready.rs,crates/text/src/messages.rs` — `cb99243`

- `[x]` **N14** the niche is bounded by the faces the pointer sees, not by the envelope
  Why: The owner reports that N9-N12 do not deliver the behaviour: turned panels still blind
   the pointer, an empty carcass with a top that covers only part of the frame is refused ('the
   empty space here is not one straight shape'), and pointing at empty space through a
   world-bounds corner of a turned product answers 'point at the empty space inside the open
   product'. The pointer also gets no say in what it points at: the shell intersects the ray
   with the world-axis box around the product envelope, then hands the niche that entry point,
   and the niche refuses any wall plane that does not cover a whole face of the envelope.
  Shape: Measure from the face the pointer points at: enter the product's own envelope (never
   its world bounds), probe along the view ray to the first surface, and place the measured
   point a micrometre in front of that face; a ray that meets only the far envelope keeps the
   entry point. Let the face plane bound the cell and drop the whole-face coverage requirement,
   so a wall that stops halfway or a top that covers part of the case still leaves a niche;
   keep holds_body for a surface standing inside the cell. Make Shape fall back to the slab cut
   with no end bevels when the wall planes cannot all be met by one flat end face, instead of
   refusing. Record the changed rule in ADR 0109 and mark 0106's coverage clause superseded.
  Done: Tests: a pointer on a wall's inner face measures from that face and the ghost ends at
   it; a turned product is entered through its own box and a ray through the old world-bounds
   corner answers nothing; a niche under a short top and between short walls still fills; a
   wall that stops halfway still yields a full-height niche beside it; Shape under a leaned
   ceiling takes the slab section with no bevels instead of refusing; the splayed and box fills
   keep their answers; the shell's one-click-one-undo tests pass with the ghost captured on the
   press; cargo xtask ci is green.
  `files: crates/model/src/project/niche.rs,crates/model/src/project/fill.rs,app/src/fill_gizmo.rs,app/src/document.rs,docs/domain/products.md,docs/decisions/README.md` — `9773ddc`

- `[x]` **N12** the shaped fill bevels its ends onto the walls, so a board meets a joined panel flush
  Why: This is the point of the bevel: once a part takes the niche's shape, a shelf or a post
   in a niche bounded by boards turned in space must meet those boards with its end face in
   their plane, or it stands with a gap. Fit mode is safe but loose; Shape with a square end
   either cuts in or leaves a wedge of air, which is exactly where the owner saw the failure.
  Shape: The fill plan of N10, in Shape mode, takes the section at the board's reference face B
   and gives each outline edge the bevel its wall asks for: with `n` the wall's free-side unit
   normal in the panel's frame, the wall's rise across the thickness gives `beta = atan(-n_z /
   abs(n_xy))`, positive for the cut that lands the A edge in the wall, and a wall
   perpendicular to the board gives zero and no record. Because a bevel only removes material,
   B must be the wide face: the plan reads the sign of every wall's n_z in the panel's frame,
   turns the board about its length axis when the wide face is the other side, which is a
   placement and not a new stance, and refuses a cell whose walls disagree in sign, where no
   flat board can fill the void. A wall nearly parallel to the board, a floor or a ceiling
   crossing the slab, makes the void a wedge no flat board can fill: Shape refuses with a
   sentence and Fit remains. When no edge needs a bevel and the section classifies as a
   rectangle or a chamfered rectangle, the fill uses the standard path of N10; a beveled board
   is a contour with bevel records. `panel.create` gains an optional bevel list, so a fill
   stays one command and one undo entry; the ghost draws the beveled A rim and the wall it
   meets.
  Done: Tests: a shelf against a wall leaned 10 degrees gets the exact angle and the wall
   plane's distance at both ends of the A edge is zero within a micrometre; the same wall
   leaned the other way turns the board and still meets it; a plumb case gives no bevel and the
   rectangle panel; a wedge void is refused; the trapezoid of two angled posts stays a contour
   with no bevels, since the walls are vertical; the ghost's far rim equals the panel's; a
   click is one undo entry; `cargo xtask ci` is green. A new ADR records the reverse placement
   and the wedge refusal.
  `files: crates/model/src/project/, crates/engine/src/panel_cmds/panel.rs, app/src/fill_gizmo.rs, crates/ui/src/editor/fill.rs, app/src/document.rs, docs/domain/products.md, docs/decisions/README.md` — `925d809`

- `[x]` **N11** a panel's end can be given a bevel angle about its edge
  Why: A board that butts a wall turned in two planes cannot meet it with a square end: its end
   face must lie in the wall's plane. The panel is one region extruded along its thickness, so
   every end face is perpendicular to the two large faces and the only angle it can express is
   in its own plane; a contour cannot hold the skew. The owner named this as the second
   difficulty, and without the parameter the fill can only leave a gap or cut in.
  Shape: `Panel` stores an optional bevel per outline edge: a signed angle in millidegrees
   about the edge's line, tilting the end face across the thickness. The outline is the edge on
   face B; face A's edge is set back by `thickness * tan beta`, so a positive angle removes
   material and the board never grows past its outline, which keeps its nominal size its stock
   size. The record is keyed by a stable source, an `EdgeId` of the nominal rectangle or a
   `ContourSegmentId` of a ring, one per source, line segments only, with the angle capped
   below 89 degrees and the resolved body required to keep one piece and a positive thickness.
   `param` folds one `PlanStep::Difference` per bevel with a wedge cutter: a small triangle in
   the plane across the edge, from the B edge to the A edge, extruded along the segment with
   the usual 1 µm overshoot through `extrusion_plan`; the core region, the analytic rectangle
   path, the cutouts and the other edges' bands are untouched. A beveled edge cannot carry a
   band, because the band would follow the nominal edge, so `panel.bevel.set` refuses a banded
   edge and the banding command refuses a beveled one, each with a sentence. The card gains the
   angle field and a clear action; the commands are `panel.bevel.set` and `panel.bevel.clear`;
   the schema moves to 24 and the goldens follow (ADR 0096); a new ADR records the parameter
   and why the outline is the B face.
  Done: Tests: a 45-degree bevel on a 100 x 50 x 18 panel removes the expected wedge and keeps
   the nominal size; a second bevel on another edge accumulates; an arc segment, a duplicate
   source, a banded edge and an angle at or past the cap are refused with typed errors; banding
   a beveled edge is refused; the card writes and clears the value; a save/load golden carries
   the record and a schema other than 24 is a readable error; one command is one undo entry;
   `cargo xtask ci` is green.
  `files: crates/model/src/panel/mod.rs, crates/model/src/panel_features.rs, crates/model/src/project/panel_cmds.rs, crates/model/src/project/mod.rs, crates/engine/src/panel_cmds/panel.rs, crates/engine/src/panel_cmds/mod.rs, crates/engine/src/commands.rs, crates/param/src/lib.rs, crates/param/src/machining.rs, crates/ui/src/panel_card.rs, crates/text/src/messages.rs, crates/project/tests/golden, crates/project/tests/scene_file.rs, docs/domain/panels.md, docs/decisions/README.md` — `82f61db`

- `[x]` **N10** the fill has two modes and prefers a standard panel when the section allows one
  Why: The owner asks for two behaviours: the part takes the niche's minimal size so it fits
   without cutting in, or it takes the whole shape the walls allow. Today there is one shape
   and no choice, and a post or a shelf is measured only one way. He also asks the program to
   decide whether the shape can be a standard panel with corner cuts or radii before it falls
   back to a contour: a contour panel loses `panel.resize`, the rectangle card and its nominal
   fields (ADR 0042), so the standard path is the one to prefer when it is exact.
  Shape: `Project` answers one fill plan for the class's `Fill` pair, a material thickness and
   a mode, and both modes start from the N9 section. Fit returns the largest rectangle with
   sides on the panel's own axes that lies inside the section, computed exactly from the convex
   polygon's breakpoints, as a nominal rectangle, and a rectangular section gives itself. Shape
   returns the section as the panel outline. Before the panel is chosen, a classifier generates
   the candidate rectangle rings and compares them with the section vertex by vertex within a
   micrometre: the nominal rectangle stays `PanelOutline::Rect`; a rectangle with asymmetric
   corner chamfers, the existing `CornerFeatureKind::Chamfer { incoming, outgoing }` with a
   positive clear length left on every edge, becomes `Rect` with those features; a ring with
   corner radii becomes `Rect` with `Radius` features; only a section that matches nothing is a
   contour. The classifier is a pure model function over a ring, so the radius path is tested
   directly even though the plane-only cell cannot produce an arc until a curved surface query
   exists. The mode is a method of the fill cell through the ribbon's existing split list: the
   primary method is Fit, the variant is Shape, the pinned method is the session's choice, and
   `ToolAction::Fill` carries the mode into `FillArm`. The post and the shelf both offer both
   modes, and the ghost, the distance fields and `panel.create` read the same plan. A section
   that is degenerate, not convex, or has no rectangle of a usable size is refused with a
   sentence.
  Done: Tests: a trapezoid gives the largest rectangle in Fit and the trapezoid ring in Shape;
   a plain box gives the same rectangle in both modes; the fit rectangle lies inside every wall
   over the whole thickness; a rectangle with one asymmetric corner cut becomes `Rect` with one
   chamfer; a rounded ring given to the classifier directly becomes a radius; a section whose
   cut would consume an edge is a contour; the mode survives a tool switch and is the one the
   ghost and the panel carry; a click is one undo entry; `cargo xtask ci` is green.
  `files: crates/model/src/project/, crates/model/src/lib.rs, app/src/fill_gizmo.rs, crates/ui/src/toolbars/spec.rs, crates/ui/src/toolbars.rs, crates/ui/src/toolbars/ready.rs, crates/ui/src/editor/fill.rs, crates/ui/src/editor/ribbon.rs, app/src/document.rs, crates/text/src/messages.rs, docs/domain/products.md` — `114d79e`

- `[x]` **N9** the niche is a convex cell of wall planes, so boards turned in space are measured
  Why: The owner reports that a niche bounded by panels turned out of the vertical gives no
   size and no shape, so neither a post nor a shelf is built; the N7 trapezoid only works when
   every side board stands plumb. Measured on this tree: a back wall leaned 15 degrees answers
   `NicheRefusal::Unrepresentable` at every cursor height, a ceiling leaned 10 degrees is
   measured at the cursor alone (696, 651 and 605 mm of height at y = 20, 280 and 540, so a
   shelf would cut into it), and a product turned 45 degrees is refused with
   `NicheRefusal::Turned` although the section is taken in the product's own frame. The cause
   is the N7 query: four rays along the product's axes are cut with the section plane at the
   cursor's height and the result is extruded along the height, which is exact only while every
   wall is vertical and the floor and ceiling are horizontal.
  Shape: The free space is the intersection of half-spaces. `Project::niche` builds a convex
   cell in the product's frame: it starts from the envelope's six planes, probes from the point
   along every current face normal and every cell vertex (plus the envelope's 26 axis, edge and
   corner directions in the first round), clips the cell by each met face's plane, and repeats
   until a round adds no plane, with a capped loop that refuses instead of spinning. Each
   face's plane must still be a surface over the face's extent, which is the current `covered`
   check run at every face vertex and at the face's middle rather than only at the void's floor
   and ceiling; no other surface's box corner may lie strictly inside the cell, which is what
   refuses a void that holds an obstacle, a notch, or two boards meeting halfway. The query
   reports the product frame's supporting planes (unit free-side normal and offset) and the
   cell's vertices; `local_min` and `size` stay the box around the cell for the callouts, and a
   turned product is measured in its own frame, so the `Turned` refusal is deleted. The fill
   keeps building a board that fits: a shelf takes the cell's section clipped over its
   thickness, each wall's half-plane evaluated at the far face, as a rectangle or a contour,
   and a post takes the same section in its own board plane (the panel's local XY against the
   product's ZY), so a splayed case offers a post again with the depth the slab really has. The
   box cases answer exactly as they do today. A curved boundary is measured by the box around
   its body, which is conservative, so a part fits with a gap and never cuts in; an exact
   curved section needs a surface query that can meet a curved face and is not part of this
   task.
  Done: Tests: a leaned wall gives a cell and a shelf that fits it; a leaned ceiling gives the
   true height over its footprint, not the cursor's; a 45-degree turned product answers instead
   of `Turned`; the splayed pair, the box, the shelf-split and the half-wall cases keep their
   current answers, the half wall still refusing; a post stands in the splayed case with the
   slab's depth; a body standing inside the cell is refused; the ghost equals the created panel
   in every case; `cargo xtask ci` is green. A new ADR records the cell and the refusal of a
   non-convex void, and `docs/domain/products.md` section 4 describes it.
  `files: crates/model/src/project/niche.rs, crates/model/src/project/surface.rs, crates/model/src/lib.rs, app/src/fill_gizmo.rs, docs/domain/products.md, docs/decisions/README.md` — `09a29e0`

- `[x]` **X35** a post stands on the niche's ceiling, so its first corner is at the top and edge 1 is the top edge
  Why: The owner read the corner order off a created post and reported it upside down. The fill
   tool stands the board with from_rotation_y(+FRAC_PI_2), which is the post stance of ADR 0105
   turned a half-turn about the same axis: the panel's length runs downward, its zero corner —
   the origin, a corner of the bottom face — lands on the void's ceiling, and edge 1 is the top
   edge. Nothing looks broken until a band ordered for the top edge arrives on the bottom,
   which is what id-addressed banding and machining exist to prevent.
  Shape: In fill_gizmo::post stand the board in the stance — DQuat::from_rotation_y(-FRAC_PI_2)
   — with the origin at the void's floor corner instead of its ceiling. One detail waits for
   the owner: with the stance the panel's z = 0 face is the face at the translation and the
   thickness runs toward -X, so either the pointer's whole-millimetre plane marks that face
   (body toward -X, the free range starts at minimum.x + gap) or it marks the far face
   (translation x + gap, body toward +X, which keeps today's ghost in its 18 mm band). The
   shelf keeps the pointer's height on its own z = 0 face and grows along local +Z, so the
   first option is the consistent one. niche.rs's angled_post helper builds the same board for
   the probe tests and follows the stance: the face on the through line stays put, the body
   stays behind it, so the rotation flips and the translation loses the thickness offset. The
   height and depth spans do not change.
  Done: A test in fill_gizmo.rs asserts the stance: the ghost's corner 1 is the bottom corner
   of the rear edge, corner 2 is 720 mm directly above it, the panel's zero lies on the void's
   floor, the thickness runs on the chosen side of the pointer plane, and the ghost stays
   inside the void at both ends of the free travel. The niche and fill tests pass with the
   updated helper and cargo xtask ci is green.
  `files: app/src/fill_gizmo.rs, crates/model/src/project/niche.rs, docs/domain/panels.md` — `8abe395`

- `[x]` **P13** the work order may be empty, and the plan says so instead of inventing a task
  Why: The order cannot be emptied: closing or deferring the last task in `## Now` is refused,
   because `STATE: task=` is required and must name the first unfinished task there. A
   milestone that parks its work in `## Next` — which is exactly where R1, K2, K3 and K4 sit
   now — leaves the plan unable to say so, so a session either invents a task or leaves a
   finished one in progress.
  Shape: The empty order becomes a legal plan state: `STATE: task=-` says no task is scheduled,
   and the gate accepts that value only while `## Now` holds no unfinished task and nothing is
   `[~`. `close` and `defer` that empty the order write that value and a `## Next` paragraph
   that starts with `Nothing is scheduled`; `take` from `## Next` claims the head again and
   moves `task=` back to an id. `status`, `next` and the dashboard read the empty state instead
   of failing on a task id of `-`.
  Done: Tests: closing the last task leaves the order empty and the plan valid; deferring the
   last one does the same; `task=-` with an open task in `## Now`, or with a `[~` task, is a
   violation; taking a task from `## Next` restores `task=` and the plan passes; `cargo xtask
   next` and `status` describe the parked work without a panic; cargo xtask ci is green.
  `files: state-contract/src/validate.rs, state-contract/src/cli/write.rs` — `67fd5b9`

- `[x]` **P12** a phase can be declared through the plan tool, not by hand-editing the legend
  Why: Filed from the class/export planning session: `task add --phase K` created the first
   task of a new phase, but the paragraph that declares what each phase letter means
   (plan/BACKLOG.md, "Phases come from the shape-base plan") is not owned by any verb, and
   `cargo xtask file` refuses BACKLOG.md on purpose. The plan therefore has two live phases (T,
   K) the legend does not explain, and the only way to fix it is a hand edit the rules forbid.
  Shape: `task add` takes an optional phase description, or a `task phase <letter> --name
   <text>` verb appends or updates the legend line in one gated write, so a session can declare
   a phase when it opens it and the paragraph can never drift from the ids in the file. A test
   covers adding a phase that the legend does not mention and updating one that it does.
  Done: A new phase can be declared without editing plan/BACKLOG.md by hand; the legend names
   every phase letter that a task id uses; cargo xtask plan and cargo xtask ci are green.
  `files: state-contract/src/cli/write.rs, plan/BACKLOG.md` — `4bb43e5`

- `[x]` **V3** the frame joins the box editor: corner and face grips, and the drawn creation gesture
  Why: The owner wants the frame created and edited exactly like the box, not with a separate
   toolkit: the reserved space and the solid are the same three lengths. Without this the frame
   is card-only while the box has grips, and the two owners of a box disagree.
  Shape: The frame plugs into the box editor of V2 as its second owner: eight corner grips and
   six face grips edit the envelope through product.envelope.set, a corner changing two sizes
   and a face one, the card keeping the three numbers and the type. Dragging a min face
   translates the placement so the opposite face stays put in the world (0082, 0088). The drawn
   gesture — base rectangle, then height — dispatches product.create, so the card and the draw
   reach the same command. The grips show whenever the frame is selected, including the
   closed-with-parts state where its dashed lines are hidden (0100). Distances typed in the
   fields during the gesture land with N8.
  Done: Tests: a corner grip changes two envelope sizes as one undo entry; a face grip changes
   one; a min-face drag keeps the opposite face still; the drawn gesture creates a frame of
   exactly the ghost size with the placeholder class; the card and the gesture produce the same
   document; the grips are checked offscreen and the drag feel by a live run; cargo xtask ci is
   green.
  `files: app/src/box_gizmo.rs, crates/ui/src/box_tool.rs` — `6f8b62c`

- `[x]` **U82** the editor opens empty: a new scene carries no demonstration panels, edges or groups
  Why: The startup document is the maker's work surface. Three sample panels, two cutouts,
   three edges, a group and a drawer teach nothing after the first run and stand in front of
   the first real piece; a maker who wants a piece now draws one with the frame and box tools.
  Shape: The shell builds the empty session at launch instead of the demonstration one: a root
   container named «Scene» and the default catalogue, which is not scene data and stays. The
   demonstration document survives only where a test needs something to draw, so it becomes a
   test fixture with a doc comment that says so, and the imports and doc lines that exist only
   for it go with it.
  Done: Tests: launching the editor yields a document with no children and a frame that draws
   nothing, asserted through the function the launcher calls; the fixture still evaluates in
   the tests that use it; cargo xtask ci is green.
  `files: app/src/scene_build.rs, app/src/main.rs` — `03a076b`

- `[x]` **V2** the cube becomes a cuboid: drawn base, pulled height, edited by corner, face and card
  Why: The only solid primitive is a cube with one size for three edges, which nothing in
   cabinet making uses. The owner asked for a parallelepiped with independent width, depth and
   height, created the way the extrusion tool already works: draw the base, then pull the
   height. ADR 0101 makes it the shared box the product frame will use too.
  Shape: PrimitiveKind::Cube and its single size are deleted; Cuboid carries width, depth and
   height, each validated by the existing primitive bounds, and the mesh builder derives the
   six faces from them. The ribbon cube cell becomes the box tool: draw the base rectangle in
   the active work plane in 1 mm steps, fix it, pull the height with the wireframe-prism
   preview through the session overlay (ADR 0093), and commit one object.primitive.create. The
   box anchors at its base min corner, so its local zero is the corner of the rectangle, and a
   drag on a max face changes one size while a min face changes it and compensates the
   placement. Cube leaves the message table, the icon set, the scene tree, the fixtures and the
   golden file in the same change; the schema is bumped with no migration (0096).
  Done: Tests: a cuboid with three different sizes builds the expected mesh and bounds; the
   drawn base and pulled height produce exactly the ghost size; a corner grip changes two sizes
   and a face grip one, each one undo entry; a min-face drag keeps the opposite face still in
   the world; cylinder and sphere still load and build; the ribbon cell, the icon and the
   messages no longer mention a cube; cargo xtask ci is green.
  `files: crates/param/src/primitive.rs` — `ce8ce93`

- `[x]` **N8** the exact-distance fields: type a distance, lock it, centre it, with the keyboard
  Why: A maker cannot place a post to the millimetre with a mouse, and the same need appears in
   three gestures: filling a niche, drawing a box or a frame, and moving a piece. The probe
   exists (N6, ADR 0103); without the fields it is a measurement nobody can state exactly.
   Studied as behaviour in an established editor, the mechanism is a live distance field per
   direction with one active field — not a dialog.
  Shape: A session overlay draws one shared number field per direction of the work plane from
   the new face to the first surface the probe found, with the unit outside (ADR 0092); exactly
   one field is active and shows the focus ring from the theme. Typing takes the mouse out of
   the gesture for that direction, Enter commits, Escape returns the mouse, Tab moves to the
   opposite direction. A field offers the semantic value «По центру» / Centred in its menu,
   which places the part in the middle of the void and yields a computed coordinate. A
   committed distance shows a lock and the next is measured from the locked face. A direction
   with no neighbour disables the field with a sentence; an impossible value is refused with a
   message and writes nothing; the whole gesture is one undo entry. The overlay is shared by
   the niche fill, the box gesture and the move tool, and the numbers come from the model
   probe, never from a second computation.
  Done: Tests over the pure parts: the active field, Tab, Enter and Escape move focus and
   commit or abandon without a write; a lock makes the second distance relative to the locked
   face; the centred value produces the midpoint coordinate; a missing neighbour disables the
   field; an impossible value is refused. The overlay is checked offscreen for the focus ring
   and the lock glyph, and a live run for the typing feel; cargo xtask rules and ci are green.
  `files: crates/ui/src/scrub.rs, app/src/main.rs, crates/ui/src/theme.rs` — `168362e`

- `[x]` **N7** a shaped niche: an angled pair of posts gives a trapezoid, and the shelf takes its outline
  Why: The owner named the trapezoid case as part of the feature, not as a later refinement:
   two posts standing at an angle reserve a trapezoid, and a shelf in it must take that shape
   instead of a box that does not fit. The six probes already report faces, so the outline is a
   consequence of the query, not a new concept (ADR 0099).
  Shape: The niche query returns the probed faces as well as the distances, builds the
   cross-section of the free space in the vertical plane facing the viewer and extrudes it
   along the depth into a geom::Region, so a slanted boundary becomes a polygon and not a
   bounding box. The shelf fill takes that region as the panel outline through the existing
   contour conversion (ADR 0042), and the ghost shows the polygon before the click. A piece
   whose free section cannot be described by one extruded polygon is refused with a sentence
   rather than approximated.
  Done: Tests: two angled posts give a trapezoid region with the expected vertices; a shelf
   created in it has the contour outline, not a rectangle; a rectangular case still produces
   the rectangle through the same path; an unrepresentable section is a readable refusal; the
   preview and the created panel agree; cargo xtask ci is green.
  `files: crates/model/src/project/niche.rs, crates/model/src/project/surface.rs, app/src/fill_gizmo.rs, crates/engine/src/panel_cmds/panel.rs, crates/ui/src/editor/creation.rs` — `0efd3b4`

- `[x]` **N6** the empty-space tool: a post or a shelf follows the cursor and is created to fit the void
  Why: This is the owner entrance to the whole product idea and, after the wall cabinet, the
   feature the program is built around: the niche is the space the frame reserves, a post is
   cut to it and a shelf spans it. The query has to exist in the model, because the tool, a
   drawing and a later report must agree on what the void is, and because a shelf crossing the
   piece must split one niche into two without anything being stored.
  Shape: The model answers the measurement (ADR 0103): probe(point, direction) reports the
   distance to the first furniture surface and what it hit — a panel face, a hardware body,
   another product shell or the envelope virtual face — and niche(point) aggregates the axes
   into a size, a world position and a shape (a box today). Both are pure document queries,
   derived and never stored, tested without a UI. The tool is bound to a class whose fill trait
   says which axis pair it takes — HeightAndDepth for a post, WidthAndDepth for a shelf — and
   draws the ghost through the session preview overlay (ADR 0093); it moves in 1 mm steps and a
   click dispatches one panel.create with exactly the ghost size and placement, so history
   holds one entry. Only the open product offers niches. The exact-distance fields and the
   centred value land in N8.
  Done: Headless tests: a probe stops at the envelope face, at a panel and at another product
   shell, and reports which; a niche shrinks around an existing part on the right axis; a shelf
   at full width splits the piece into two niches and the query above and below returns the two
   boxes; a niche reports a world position and a shape, not only three lengths; the ghost size
   equals the created panel size; a click is one undo entry; the tool refuses when no product
   is open; only classes with a fill can be chosen; the ghost is checked offscreen and the 1 mm
   feel by a live run.
  `files: crates/model/src/project/niche.rs, crates/model/src/project/surface.rs, crates/ui/src/editor/fill.rs, app/src/fill_gizmo.rs, app/src/document.rs` — `13a42ad`

- `[x]` **N5** the furniture move tool: floor-bound or free by class, no interpenetration, with snapping
  Why: The current translate tool moves anything anywhere, which is right for geometry and
   wrong for furniture: a floor cabinet must not fly, and two pieces must not pass through each
   other. The mount trait exists for exactly this and today has no consumer.
  Shape: A furniture move tool reads mount from the product class: Floor constrains the drag to
   the floor plane (the vertical is fixed at zero), Wall stays free. Collision follows ADR
   0102: a body stops at contact with another body and a shell stops at contact with another
   shell, so no product is half inside another envelope while containment stays legal. Snapping
   to the floor, to the frame virtual faces of the product and its neighbours, to a
   neighbouring part face and to the 1 mm grid, with the constraint applied to the preview and
   one node.placement.set on release, so a drag is one undo entry. The drag reads the probe
   (ADR 0103) for contact and snap targets; typed distances during the drag arrive with N8.
  Done: Tests over the pure constraint math: a Floor product cannot change height; a Wall
   product can; a drag that would intersect another product stops at contact; snapping lands on
   the grid and on a face; one undo restores the whole drag. The frame and the class attributes
   drive the behaviour without a code literal check.
  `files: app/src/translate_gizmo.rs, app/src/gizmo_math.rs, crates/model/src/project/move_query.rs` — `1c82740`

- `[x]` **N4** the creation guard: a furniture part is created only inside the open product
  Why: The rule "no furniture part outside an open product" is worth nothing if a palette
   entry, a shortcut or a future assistant can bypass the button that enforces it. ADR 0098
   therefore puts the guard in the command enabled check, where every dispatch path meets it.
  Shape: panel.create, facade and fitting creation read session.active_product and the class
   level: a class of level Part or Fitting is refused when no product is open or when the
   target parent is not inside it, with one of two messages and no write. Primitives, drawn
   figures, mesh objects and hardware models stay free. Every fixture and test that created a
   panel under the root gains a product and an opened session, or asserts the refusal; the
   testkit fixture grows a product so the mechanical change stays in one place.
  Done: Tests: refuse with no product open and with a closed product; refuse when the parent is
   outside the open product; allow when it is inside, including a nested group; a primitive
   still creates without a product; nothing is written on a refusal and the history is
   untouched; cargo xtask ci is green.
  `files: crates/engine/src/class_rules.rs, crates/engine/src/commands.rs, crates/engine/src/session.rs, crates/engine/src/panel_cmds/panel.rs, crates/engine/src/object_cmds.rs, crates/text/src/messages.rs, crates/model/src/testing.rs, crates/testkit/src/lib.rs, crates/ui/src/editor/tests.rs` — `187d42e`

- `[x]` **N3** one product is open at a time, opened by a double click and never written to the file
  Why: The owner ruled that one product is open at a time and that a furniture piece is created
   through a card and is open the moment it exists: press add frame, enter the dimensions, and
   the next part goes inside it without another gesture. Without this the creation guard has
   nothing to point at and a new project has no first step.
  Shape: Session carries active_product: Option<Id>, opened and closed by view operations,
   cleared per tab and never serialised; opening another replaces the previous one, and
   product.create (N1) opens the new frame in the same user action — a command followed by a
   session operation, never an open flag in the file. The ribbon gains one cell, add frame,
   which opens a card: width, depth and height in 1 mm steps and a searchable list of product
   classes defaulting to the placeholder. Placement is deterministic: the origin in an empty
   scene, otherwise beside the nearest product on the floor, clear of every envelope, and
   selected. The double click in the viewport and the click on the tree both open; nothing here
   dispatches a document command. The card is the numeric path; the drawn gesture (rect then
   height) reaches the same command and arrives with the box tool (V3), so this task does not
   wait for it.
  Done: Tests: adding a frame opens it and the next panel lands inside; in an empty scene the
   frame is at the origin, otherwise beside the nearest product and clear of every envelope;
   opening A then B leaves B open; closing leaves none; the state is not in the saved file; a
   double click on a part does not open a product that does not contain it; each tab keeps its
   own open product; the card is driven through an egui context; cargo xtask ci is green.
  `files: crates/engine/src/session.rs, crates/ui/src/scene_tree.rs, app/src/main.rs` — `5f5a232`

- `[x]` **N2** the product frame is drawn as a dashed wireframe that never picks
  Why: The envelope is useless if nobody can see it and nobody can click it: the owner
   described the frame as a dashed wireframe that is picked to select, open and move the piece,
   and the picture has to say whether the piece is open, closed and empty, or closed with
   parts. It also has to be visibly not a body, or it will be grabbed by mistake.
  Shape: The scene description gains one frame item per product — the envelope in world space,
   lines only; the renderer draws it dashed with no fill after the solid pass, with no depth
   write. Three states per ADR 0100: open and active in the active line colour, closed and
   empty in the inactive line colour, closed with parts not drawn at all. Picking uses the
   envelope, not only the lines: a single click on a line or on empty space inside the piece
   selects the frame, a click that hits a solid picks the solid, and when several products
   contain the point the innermost wins. The shell rebuilds the item with the rest of the scene
   and keeps it out of the solid pipelines.
  Done: An open product draws active dashed lines, a closed empty one inactive dashed lines, a
   closed one with parts draws none; a click inside empty space selects the frame, a click on a
   panel selects the panel, a click on a nested product selects the inner one; a click through
   the frame behind it still reaches what is behind; the colours come from the theme and are
   checked offscreen; cargo xtask ci is green.
  `files: crates/scene/src/lib.rs, crates/render/src/lib.rs, app/src/scene_build.rs` — `36d4dde`

- `[x]` **N1** the product entity: a container with a class and an authored envelope, created by a command
  Why: Reports, the export and the creation guard all need the same answer — which piece is
   this part in and how big is that piece — and today nothing in the document carries it. ADR
   0097 settled the shape: a product is an ordinary container with a class of level Product and
   an authored envelope, not a new node kind.
  Shape: Container gains an optional Envelope (three micrometre lengths) with validation, and
   the model refuses the two mismatches: an envelope on a container whose class is not level
   Product, and a product class without one. node.duplicate copies it,
   node.component.convert_to_group clears it with the class, and a product is never a
   descendant of a product. product.create takes parent, name, class, envelope and placement,
   and assigns the registry placeholder «изделие общего назначения» when no class is given, so
   a product always has one. product.envelope.set edits the box and never a child size.
   Accessors product_of(id) and products() walk the tree once; parent_id and product_id stay
   uncomputed in the document. The schema is bumped; ADR 0096 means no migration, only a
   regenerated golden file.
  Done: Tests: create a product with an envelope, and one with the placeholder class; refuse an
   envelope without a product class and a product class without an envelope; refuse a product
   under a product; duplicate copies the envelope; convert_to_group drops both; a bad envelope
   is a typed error; product_of returns the nearest product for a shelf two levels down; cargo
   xtask ci is green.
  `files: crates/model/src/container.rs, crates/model/src/class.rs, crates/model/src/project/product_cmds.rs, crates/model/src/project/query.rs, crates/model/src/project/property_cmds.rs, crates/model/src/project/mod.rs, crates/engine/src/product_cmds.rs, crates/engine/src/commands.rs` — `a049094`

- `[x]` **T4** class traits gate the editor: what the class forbids, the command and the gizmo refuse
  Why: Traits only matter if the program refuses what the class forbids. Without this the class
   table is documentation: a worktop still stretches across its width, a hinge still offers
   resize, and the cutting list still has no flag to read.
  Shape: The enabled check reads extent, operations and host: panel.resize and the mesh
   commands refuse a LengthOnly or None class on the forbidden axis, edge banding refuses a
   class without EdgeBand, cutouts refuse a class without Cutout, and mounting checks host. The
   gizmo offers free, length-only or no handles from the same accessor. One accessor exposes
   nesting and measure for the cutting list and the export that follow.
  Done: Tests: a worktop resizes by length only, a hinge offers no resize and no banding, a
   fitting never enters nesting, and changing a class row flips the behaviour without touching
   the command; no code path compares a class literal outside a test.
  `files: crates/engine/src/class_rules.rs, crates/engine/src/commands.rs, crates/engine/src/node_cmds.rs, app/src/gizmo_math.rs` — `173acb4`

- `[x]` **T3** the inspector assigns a class from the registry tree instead of typing six digits
  Why: docs/domain/classes.md §6 says the inspector assigns a class from the registry tree;
   today it edits a raw GG.TT.VV text field, so a saved project can hold a code the registry
   never heard of, and nothing shows a user what the digits mean.
  Shape: A picker per the ui-design skill: one search field over label, slug and alias, the
   tree group to type to variant, retired rows hidden, an explicit unclassified row, and the
   current class marked. The scene-tree badge shows the label with the code in the tooltip; the
   property card shows a class row instead of a text edit. No new command: assignment stays
   node.property.set with the reserved key.
  Done: A click assigns a class and one undo entry restores the previous one; searching полка,
   shelf and the alias finds the same row; a retired class cannot be assigned but still
   renders; the picker state is tested through an egui context and the result is checked
   offscreen.
  `files: crates/ui/src/properties_card.rs, crates/ui/src/scene_tree.rs` — `fcc5041`

- `[x]` **T2** the class registry is data in the model, and the program can see what it is looking at
  Why: Today the model validates the shape of a code (group non-zero, a variant needs a type)
   but not its meaning: 20.01.09 is accepted although no such type exists, and no algorithm can
   ask what an object is. The class registry turns the code into something the program can see
   with, and ADR 0094 is the accepted design.
  Shape: furntype.rs becomes the class module: ClassCode (six digits, three levels, 000000
   unclassified), TraitSet as a bit mask, and a const registry table whose inheritance is
   resolved at compile time so a lookup never walks parents. PropertyValue::FurnType becomes
   PropertyValue::Class under the reserved key class, query.rs renames with_furntype_under to
   with_class_under, assignment rejects a code the registry does not know while loading keeps
   an unknown number. A test compares the registry with the table in docs/domain/classes.md.
   The schema is bumped because the stored serde tag changes, and ADR 0096 means no migration.
  Done: Tests: lookup and inheritance per level; a contradictory override is rejected; an
   unknown code is refused on set and kept on load; the document table equals the registry row
   for row; no code literal is compared outside a test; cargo xtask ci is green.
  `files: crates/model/src/class.rs, crates/model/src/properties.rs, crates/model/src/query.rs` — `de739a0`

- `[x]` **K1** the document format loses its past: migrations, aliases and older golden files are deleted
  Why: Measured 2026-11-12: nine golden files scene-v7..v20, two tree-walking migration passes,
   serde aliases for renamed fields, a separate error path for a newer schema, and a
   version-by-version history in two domain documents — all of it protecting files no user has
   ever saved. ADR 0096 makes the rule explicit and this is the commit that spends it.
  Shape: Delete the migration functions and their tests, the older golden files, and every
   serde alias that exists only for a previous field name. Keep one schema_version, one golden
   file for the current schema, and one readable error for any other number (older or newer).
   The envelope keeps format_version as it is. docs/domain/scene-file.md §7 and
   docs/domain/document.md §8 already state the rule; this task makes the code match them. A
   default stays only where the field is optional in the current layout.
  Done: cargo test -p model -p project is green with one golden file; a
   file with any other schema number is rejected by the same sentence; rg finds no migration
   pass and no alias for an older name; the two domain documents no longer describe a
   migration; cargo xtask ci is green.
  `files: crates/model/src/project/wire.rs, crates/project/tests/scene_file.rs, crates/project/src/lib.rs, docs/domain/scene-file.md` — `10b1079`

- `[x]` **T1** the class table is written down and approved, so the registry has content before it has code
  Why: ADR 0094 fixes the mechanism, not the content: a registry without rows is a shape with
   nothing to say, and every later task reads the table (the model, the picker, the trait
   gates, the export). Until the rows are written and approved, none of them can start without
   inventing classes in code.
  Shape: docs/domain/classes.md grows the full tree: groups 10 seating, 20 lying, 30 storage,
   40 work and dining surfaces, 50 fittings, 60 appliances, 70 boards and trim, with 80 and 90
   reserved, plus the editor placeholder row «изделие общего назначения» / general product
   (level = Product, never offered for a part) that product.create assigns when the card names
   no type. Every type and variant carries its traits (supply, measure, nesting, extent,
   operations, host, level, opening, mount, fill) and its slug; TT 90..99 stays reserved for
   local codes. Product rows get level = Product and a mount, part rows get a fill, and a
   product class is named by its function (a wall cabinet is 30.01.02), never by a product code
   range: 0094 removed that axis. Each row must earn its code by a rule difference or a
   separate report line, and the hinge example (card versus spring, then
   overlay/inset/half-overlay) is the worked case. furntypes.md and PROJECT.md point at the new
   table; the old registry stays only as history.
  Done: The table covers every family the milestone needs; every row names all ten traits it
   applies to; the product rows carry level = Product and mount, the part rows carry fill; the
   placeholder product row exists and is never offered for a part; a fixture set (cabinet,
   shelf, side, back, door, spring hinge, runner, worktop, plinth) resolves against it and
   shows the intended report and editor behaviour; the owner has approved the rows entry by
   entry.
  `files: docs/domain/classes.md, docs/domain/furntypes.md, PROJECT.md` — `92276c7`

- `[x]` **U81** the interface renders offscreen to a PNG, so colour, contrast and translucency are checked without a window on the owner's screen
  Why: The eyes-only list in .pi/skills/ui-design/references/checklist.md — the light theme, a
   55 % panel over the model, 200 % scale — cannot be answered from rectangles, and today the
   only way to answer it is to start the app while the owner is working. An offscreen render
   into target/ui-shots answers it silently and leaves a picture the session can read.
  Shape: After U77's seam: a wgpu instance and adapter with no surface, a device and queue,
   egui_wgpu::Renderer on the app's own frame, a texture with RENDER_ATTACHMENT and COPY_SRC,
   copy_texture_to_buffer and a PNG writer under target/ui-shots. One ignored test renders the
   matrix: three presets, dark and light, panel opacity 55, 92 and 100, panels expanded and
   folded, 100 and 200 % scale, on the same fixture scene. No adapter prints one sentence and
   skips, so the check is safe on a machine without a GPU; the PNGs are looked at, never
   compared pixel by pixel in CI.
  Done: A run writes one PNG per cell of the matrix into target/ui-shots with a name that says
   the cell; a machine without an adapter skips with a readable sentence; the image at 55 %
   shows the model through the panel and the light image is not washed out; cargo test
   --workspace and cargo xtask ci stay green without a GPU.
  `files: app/src/main.rs, crates/render/src/lib.rs, crates/ui/src/theme.rs, crates/testkit/src/lib.rs` — `b370740`

- `[x]` **U80** cargo xtask ui-rules fails a literal colour and a raw egui host outside the module that owns it
  Why: theme.rs owns the colours and three modules own the overlay hosts, but nothing checks
   it: a literal Color32 in a card looks right in the dark palette and breaks the light one,
   and a private egui::Window escapes Chrome::covers and the one overlay order, then swallows a
   click that should have been a pick. Review catches this sometimes; a parse catches it every
   time.
  Shape: A new xtask/src/ui_rules.rs that parses the source with syn rather than grepping text,
   so an alias cannot slip past. Refused outside crates/ui/src/theme.rs: Color32::from_rgb,
   from_rgba*, from_gray, the named constants and a raw struct literal. Refused outside a table
   of owners (the shell's side_panels, status_bar, view_cluster, strip and ui's palette,
   settings, home): egui::Area, Window, Panel, SidePanel, TopBottomPanel, CentralPanel, Popup.
   The table is a const in the check, so adding a surface is one row and no allowance comment.
   Join cargo xtask ci after layers.
  Done: Tests: a literal colour in ui/panel_card.rs fails and the message names file and line;
   a host in a card fails; theme.rs and every owner in the table pass; an alias (use
   egui::Color32 as C) is still caught; the real tree passes; cargo xtask ci runs the step.
  `files: xtask/src/ui_rules.rs, xtask/src/main.rs, crates/ui/src/theme.rs, crates/ui/src/icons.rs, crates/ui/src/panel_card.rs, app/src/side_panels.rs` — `7d78778`

- `[x]` **U79** cargo xtask skills keeps the project skills honest: every path, command and sibling they name exists, and the frontmatter is what the loader needs
  Why: A skill that names a file or a `cargo xtask` command that is gone sends the next session
   to nothing, and the router line in `AGENTS.md` §1.3 is the only thing that makes the design
   skill load reliably. The move to `.pi/skills` also showed that pi parses frontmatter as
   strict YAML: an unquoted colon in a description silently loaded no skill at all, and nothing
   in the gate noticed.
  Shape: A new `xtask/src/skills.rs` in the shape of the other checks. It reads `AGENTS.md`,
   `.pi/skills/**/*.md` and `.pi/prompts/*.md` and fails with a sentence when: a path named in
   backticks or as a markdown link does not exist; a `cargo xtask <name>` is not a command of
   the tool; a `references/*.md` a skill names is missing; the frontmatter `name` is not the
   folder name; `description` is missing, empty or unquoted; a `SKILL.md` is over 200 lines or
   a reference over 150; `AGENTS.md` §1.3 does not name the design skill. Tests use fixture
   trees, one per refusal, and the real tree must pass. Join `cargo xtask ci` after `docs`.
  Done: Each refusal has a test that names the offending file; the real tree passes; cargo
   xtask ci runs the new step and fails when a path in a skill is renamed away.
  `files: xtask/src/main.rs, AGENTS.md, .pi/skills/ui-design/SKILL.md, .pi/prompts/ui-review.md` — `5ff6bb7`

- `[x]` **U78** the shell's frame is checked without a window: the scene rectangle, the layer order, Chrome::covers and the keys are asserted on the real app
  Why: U66 and U72 are accepted with sentences like "the panels narrow no view", "a click on a
   panel selects nothing" and "both themes checked by eye"; each of those is re-verified today
   by starting the app on the owner's screen. After U77 the same frame runs in a test, so the
   sentence becomes an assertion and a regression cannot come back quietly.
  Shape: A test module beside the shell (app/src/frame_tests.rs, declared from
   main.rs) with one helper that builds the app headless and drives RawInput. Cover: the scene
   rectangle and the active camera aspect are identical with both panels expanded, folded and
   hidden and with the ribbon open and folded; a click on a panel is chrome and starts no pick,
   no border drag and no camera gesture, while a click just outside selects; two-column and
   quad tile the view rect exactly and their dividers stay grabbable; a modal owns the keys, so
   no save, undo, reframe or tool change happens under it; no fold, hide or camera move writes
   a revision. Keep the assertions on public shell facts, not on private fields.
  Done: Every listed assertion is a test that fails when the rule is broken, proven by
   temporarily reverting one line of Chrome::content and one of the key handler; cargo xtask ci
   green.
  `files: app/src/frame_tests.rs, app/src/main.rs, app/src/document.rs, app/src/shortcuts.rs` — `04e6a7d`

- `[x]` **U77** the shell's one frame is callable without a window, so a session can check the real interface silently
  Why: Z3LApp implements eframe::App::ui and holds render_state: egui_wgpu::RenderState,
   so only the running window can drive the real interface: the checks in crates/ui exercise a
   card or a field in isolation, and a shell rule — the scene rectangle, the layer order,
   Chrome::covers, a key while a modal is up — is verified by starting the app. The owner wants
   those checks to run while he uses the machine.
  Shape: Move everything App::ui does today into an inherent Z3LApp::frame(&mut self,
   ui: &mut egui::Ui); the trait method delegates and ignores its Frame. Make the GPU handle
   optional, so a test builds the app with no device, no adapter and no window and the paint
   callback is skipped instead of registered. Give SettingsStore a constructor on an explicit
   path, so a test never reads or writes the workspace file in the OS config directory; build
   the document, the tabs and the settings from testkit fixtures. No behaviour change in the
   window: the same frame, the same order.
  Done: Tests: a headless egui::Context runs frame twice and the second frame is stable (no
   panic, no document revision); the app constructs and runs with no GPU and no window; the
   workspace settings file is byte-identical after a headless run; the window still opens and
   draws by eye. cargo xtask ci green.
  `files: app/src/main.rs, app/src/tabs.rs, app/src/settings_store.rs, crates/testkit/src/lib.rs` — `d6d0a4b`

- `[x]` **U76** the ribbon holds tools only: the polygon sides, primitive size and extrude height fields leave the tool row and their typed values become session defaults
  Why: Three `CellSpec::Field` cells take two 34 pt cells each and turn a row of icons into a
   form; `show_field` draws a `TextEdit`, the state carries three strings, and `FieldRefusal`
   exists only to explain a bad field. The object card already edits a polygon sides and a
   primitive parameters, and the extrude pull has its own numeric popup. The owner wants no
   value fields in the toolbar.
  Shape: Delete the three `CellSpec::Field` entries, `FieldSpec`, `FieldKind`,
   `CellSpec::Field`, `show_field`, `FieldSpec::COLUMNS` and `field_text_mut`;
   `GroupSpec::cells` becomes a tool list (or keeps one tool variant) and `columns()` counts
   live tools. Keep the three values as typed session defaults on `Toolbars` (`primitive_size:
   Length`, `extrude_height: Length`, `polygon_sides: u32`) initialized from the existing
   constants; `Editor::set_extrude_height` updates the typed default instead of a text. `ready`
   always sees a valid value, so `FieldRefusal` and its messages go. The object card stays the
   editor for polygon sides and primitive parameters; the extrude pull and its popup stay the
   editor for a height. If a value loses its only editor, record it in `plan/debt.md` rather
   than keeping a ribbon field.
  Done: Tests: no tab draws a `TextEdit` or a numeric cell; `GroupSpec` columns and the tab
   width count tools only; a polygon is created with the default side count and its sides can
   be changed in the object card; a primitive is created at the default size and its parameters
   can be changed in the card; an extrusion uses the default height and the pull still changes
   it and makes that the next default; no `FieldKind`, `FieldRefusal` or field message remains;
   `cargo xtask ci` green.
  `files: crates/ui/src/toolbars.rs, crates/ui/src/toolbars/spec.rs, crates/ui/src/toolbars/state.rs, crates/ui/src/toolbars/ready.rs, crates/ui/src/editor/ribbon.rs, crates/ui/src/object_card.rs, crates/text/src/messages.rs` — `81f9e6b`

- `[x]` **U75** the ribbon group caption has air above and below and sits one quiet step below the control tone instead of on the darkest chrome
  Why: The caption band is 12 pt with a 9.5 pt face, so the capital text touches the rule and
   the tool row, and `theme::band` is `extreme_bg_color`, the darkest chrome, which makes the
   strip read as a hole. The owner wants a calmer band, slightly darker than the buttons.
  Shape: Raise `RIBBON_CAPTION_HEIGHT` from 12 to 16 pt so the 9.5 pt capitals have at least 3
   pt above and below; update `toolbars::height` (open 72 to 76, folded stays 29),
   `plan/map.md`, the U68 metric note and every golden that names 72. Add
   `theme::caption_band(ui)` as a small mix of `control(ui)` toward `band(ui)` (about 30 %) and
   use it for the group caption instead of `theme::band`; keep `text_dim` and the hairline. The
   tool row stays 30 pt and no tool moves.
  Done: Tests: the caption is optically centred with at least 3 pt clearance at 9.5 pt;
   `caption_band` is darker than `control` and lighter than `band` in every preset x variant,
   and `text_dim` on it clears 3:1; `height(true)` is 76 and `height(false)` is 29, and the
   drawn strip matches; the tool row still measures 30 pt; both themes checked by eye on all
   five tabs.
  `files: crates/ui/src/toolbars.rs, crates/ui/src/theme.rs, plan/map.md` — `154b007`

- `[x]` **U74** a tool with variants is a split button: the main face runs the pinned method, a joined caret face opens the list, and pinning changes the main face without covering a shortcut
  Why: U67 made the whole 34 x 30 cell open the list when a tool has variants, so the common
   method needs two clicks and the glyph never says which method a click runs. The pin is a 20
   x 12 control in the same right-to-left row as the shortcut, so it covers the key label, and
   pinning leaves the main cell unchanged. The owner wants two independent faces inside one
   button.
  Shape: Split the cell into two hit rectangles inside the same 34 x 30 control: a main face
   that runs `pinned_index` and a caret face of at least 10 x 10 that opens or closes the list.
   Draw one resting fill and let hover, press and the armed tint apply to the face under the
   pointer; no gap between the faces. The main face draws the pinned method icon when it has
   one, otherwise `tool.icon`, and its hint names the pinned method and its shortcut; the caret
   hint names the list. A main-face click while the list is open runs the pinned method and
   closes it; the caret only toggles. Keep the keyboard rules. In `list.rs`, reserve fixed
   columns `[glyph][label with ellipsis][shortcut][pin]`, with at least 6 pt apart, so the pin
   never overlaps the shortcut. The pin is not drawn at rest: it appears on the row under the
   pointer and on the row the keyboard highlights, while its column stays reserved so the label
   and shortcut never shift; the pinned row keeps its accent bar and fill as the persistent
   marker, and the pin hint says it becomes the main method. Pinning writes
   `ribbon.pinned_variants` and redraws the main face at once; the list may stay open under the
   new accent.
  Done: Tests: a main-face click on a multi-method tool runs exactly the pinned method and
   opens nothing; a caret click opens the list and runs nothing; the caret closes an open list;
   after a pin, a main-face click runs the new method and the cell draws its icon and hint; a
   pinned method without artwork falls back to the tool icon; pin and shortcut rects do not
   intersect on any row in either language; the pin is not drawn on an idle row, appears on
   hover and on the keyboard-highlighted row, and its reserved column keeps the label and
   shortcut from moving; the pinned row stays marked when the pin is hidden; Escape, outside
   click and tab change still close; opening, caret and pin write no document revision. Both
   themes and 100 and 200 % scale checked by eye.
  `files: crates/ui/src/toolbars.rs, crates/ui/src/toolbars/spec.rs, crates/ui/src/toolbars/list.rs, crates/ui/src/toolbars/state.rs, crates/ui/src/icons.rs, crates/text/src/messages.rs` — `b459feb`

- `[x]` **U73** the corner orientation widget avoids the ribbon and both side panels, and the display-settings popover can hide it
  Why: `gizmo::widget_rect` takes the top-right of the active view minus the ribbon only, so
   the inspector covers the cube and its home and projection buttons. The widget has no on/off
   switch, while the owner wants one in the bottom cluster settings.
  Shape: Add `ViewCluster::show_widget: bool` (default true) and a checkbox in
   `settings_popover` beside the angle readout, with a `text` label and hint;
   `Document::viewport` skips `Gizmo::show` when it is false and keeps the gizmo state. Place
   the widget from the part of the view no chrome covers: start with the view rect, remove the
   ribbon band at the top, then remove the right panel when its rect overlaps the candidate
   top-right corner (expanded or folded), then the left panel on the mirrored corner; never
   return a rect that intersects `PanelRects` or the ribbon. If neither top corner has room,
   return `None` as today. Keep the function pure and the readout outside the hit rect.
  Done: Tests: the widget rect never intersects a panel or the ribbon for every panel
   visible/expanded pair, both layouts and a 1280 and 640 pt window; expanding the right panel
   moves the widget left of it and folding it leaves the widget clear; hiding the widget draws
   no cube, home or projection button and consumes no click; the switch does not change the
   document revision; the label and hint resolve in both languages. Checked by eye in both
   themes and at 200 % scale.
  `files: app/src/gizmo.rs, app/src/document.rs, app/src/view_cluster.rs, app/src/side_panels.rs, crates/text/src/messages.rs` — `45283da`

- `[x]` **U72** the side panels are a true overlay: the scene keeps one rectangle and one camera however a panel folds, and the translucent panel shows the furniture drawn under it
  Why: U66 gave both panels `Area`s over a full-width viewport, but `Chrome::content` still
   narrows the rectangle the split views tile by the panel width. Folding the tree therefore
   changes the camera aspect and pans the image, and at 92 % the panel blends with the clear
   colour instead of the furniture. The owner wants a continuous scene under the chrome.
  Shape: Make the scene rectangle depend on the ribbon band only: `Chrome::content` (or a new
   `Chrome::scene`) returns the area below the ribbon and ignores both panels.
   `Layout::regions`, the render target, the egui image and the active-view camera aspect read
   that rectangle, so folding, hiding, collapsing or expanding a panel changes no view rect and
   no camera. The panels remain `Area`s on `Order::Middle` above the image; `Chrome::covers`
   still makes a pointer on a panel chrome, never a pick, a border drag or a camera gesture.
   `frame_all` now fits the view below the ribbon, because the panels no longer narrow it; if
   that is not wanted, the task records the question rather than reintroducing the shrink.
   Update ADR 0080 and the U66 note to replace the split-tiles-only-uncovered clause.
  Done: Tests: `Layout::regions` and the active camera aspect are identical with both panels
  expanded, folded and hidden, and with the ribbon open and folded; the scene image is painted
  in the full view rect and a 55 % panel visibly shows it; a click on a panel selects nothing
  and starts no camera or border drag, while a click just outside selects; two-column and quad
  layouts still tile the view rect exactly and their dividers stay grabbable outside the
  panels; no document revision on any fold or hide. Both themes checked by eye with the panels
  at 55, 92 and 100 %.
  `files: app/src/side_panels.rs, app/src/document.rs, app/src/main.rs, app/src/strip.rs, docs/decisions/0080-the-tool-strips-float-over-the-design-space.md` — `c23e14b`

- `[x]` **M72** the figure, primitive and typed-property numbers use the shared field
  Why: U65 converted the placement, pivot, panel, camera and light cards to the shared 76 px
   field with the unit outside and a per-field commit policy. The figure and primitive
   parameter fields still draw their own 100 px text edit with a hint, behind an Apply button,
   and a typed Length or Angle property is a text edit as well.
  Shape: Route every number in these cards through Scrub: field of view and height style units
   outside the box, Live for a value the user feels out, OnRelease for a figure parameter that
   costs a rebuild. Remove ApplyFigure and the primitive Apply; a property Length or Angle
   keeps its numeric draft keyed by the property name and commits through the field.
  Done: Tests: a typed figure parameter commits once after the debounce and one drag is one
   undo entry; no numeric TextEdit is left in either card; an invalid entry keeps the value and
   marks the box red.
  `files: crates/ui/src/object_card.rs, crates/ui/src/properties_card.rs, crates/text/src/messages.rs` — `78abf51`

- `[x]` **M71** a previewing operation gets a command bar with a check and a cross, and a slow rebuild reports busy
  Why: U65 delivered the field anatomy and the commit policy; the previewing half of the
   owner's request has no operation to preview: the ribbon's boolean tools are `planned`, and
   extrude is a shell gizmo with its own Enter/Escape number popup.
  Shape: Add a session preview: an engine-side overlay of the document that a previewing
   command fills without a revision or an undo entry, discarded on cancel. Then one command bar
   at the bottom centre of the viewport — command name, the shared 76 px field with its unit
   outside, check (Enter) and cross (Escape), idempotent on a double click — starting with
   extrude and boolean. While a rebuild runs longer than ~250 ms the status bar says
   «Перестроение…», the last good geometry stays, and Escape cancels the pending command.
  Done: Tests: the preview changes no revision and no history; the check applies once however
   often it is clicked; the cross restores the pre-command state; a simulated slow rebuild
   reports busy and the window stays responsive.
  `files: app/src/status_bar.rs` — `3abe271`

- `[x]` **U64** the status bar shows the tool and counts; the owner wants the selection context in the centre — name, kind, size, material, edge banding, warnings — and the three display sliders renamed and moved to Settings → View.
  Why: The card should not carry derived context, and the display names are ambiguous: «Сетка»
   is the floor grid, not the 10 mm snap; «Рёбра» collides with furniture edge banding. The
   zones, the summary fields, the slider mapping and the reset values are in
   `plan/notes/U64.md`.
  Shape: Build one `StatusSummary` per frame from the already-resolved selection (no document
   scan): kind, name, count, size, material, edge banding and a warning slot; draw it as the
   centre zone of the status bar with chips and an ellipsis, the command prompt on the left and
   snap/projection/state on the right. Rename the cluster sliders: «Сетка пола» (grid
   brightness), «Контуры» (form outline strength), «Контактная тень» (contact shadow strength);
   keep on/off toggles in the cluster plus a «Настроить…» link; move the three strengths and a
   «Сброс» (60/70/40) to Settings → View; move «все рёбра треугольников» under «Дополнительно»
   as a diagnostic. Label the snap toggle «Привязка 10 мм», not «Сетка». Future parameters are
   new fields on the summary, not a new row.
  Done: Tests: the summary is derived from the selection without a second scan; a single
   selection shows name, kind, size and material; a multi-selection shows the count; a long
   line elides and keeps a tooltip; the status bar reports «Перестроение…» while a rebuild
   runs; the settings round-trip keeps the three strengths and the reset restores 60/70/40; the
   cluster no longer draws the triangle diagnostic; the status bar reads «Привязка 10 мм». Both
   themes and a narrow window are checked by eye.
  `files: app/src/status_bar.rs, app/src/view_cluster.rs, crates/ui/src/settings.rs, crates/ui/src/theme.rs` — `7703a06`

- `[x]` **U65** inspector fields carry units inside the editable text, are wide, and some edits need Apply; the owner wants numbers only at 76 px, immediate feedback with a short debounce, one undo per value, and a command bar with a check and a cross for operations that preview.
  Why: A unit inside the field is selected with the number and reads as data; Apply adds a
   click to every change; typing «120» rebuilds three times. The field inventory, the commit
   policy and the undo rules are in `plan/notes/U65.md`.
  Shape: Keep `scrub.rs` as the drag source and add a per-field commit policy: `Live` (scrub,
   every frame), `Debounced(150 ms)` (typed text and the numeric preset fields) and `OnEnter`
   (the rare value that must not rebuild while typing). Typed text commits on Enter or blur;
   invalid text keeps the old value and shows an inline error; one edit session per value
   coalesces the keystrokes and the drag into one undo entry. Units leave the editable string:
   they go to the section header («Размеры, мм», «Поворот, °»); fields are 76×22,
   right-aligned, tabular. The cards keep scrolling and folding. For operations with a preview
   (extrude, boolean), add a command bar with one ✓/✕ pair and Enter/Esc; no per-field Apply
   remains. A slow rebuild shows «Перестроение…» in the status bar and keeps the last good
   geometry; Esc cancels.
  Done: Tests: an invalid entry leaves the value and the revision untouched and shows the
   error; typing 1-2-0 commits once after the debounce; a drag commits one undo entry and
   Escape during the drag restores the value; Enter and blur commit; no unit glyph is part of
   the editable string; the command bar applies exactly once (a double click on ✓ is
   idempotent) and Esc restores; a simulated slow rebuild reports busy and the window stays
   responsive; every inspector card is checked for the new field width and headers.
  `files: crates/ui/src/scrub.rs, crates/ui/src/panel_card.rs, crates/ui/src/placement_card.rs, crates/ui/src/pivot_card.rs, crates/ui/src/settings.rs` — `8e7e5bb`

- `[x]` **U66** side panels are docked and opaque; the owner approved the M2 layout — panels floating over the scene at 92 % opacity, one opacity setting for ribbon, panels and clusters, collapse-all and hide-all buttons, neutral chevrons and an animated inset.
  Why: The panels are egui panels in the layout flow while the ribbon floats; the fold chevrons
   are ambiguous and there is no way to clear the chrome. M2 is the most invasive part of the
   accepted combo: the viewport must render under the panels and picking must ignore the
   covered rects. Geometry, contracts and tests are in `plan/notes/U66.md`; metrics in
   `plan/notes/U71.md`.
  Shape: Turn both side panels into `Area`s at `Order::Middle` over a full-width viewport, with
   a `panel` fill at the shared opacity; pass the covered rectangles to the shell so the scene
   gizmo, the selection rectangle and the split-view layout ignore them. The top inset follows
   the ribbon band plus 8 px; animate the ribbon height (150 ms) so the panels move smoothly on
   a fold. Add the three tab-row buttons: collapse all (both to 34 px strips, remembering the
   prior state), hide all (both hidden, remembering), fold ribbon. Replace the chevrons with
   the neutral `panel-left`/`panel-right` glyphs pointing to the collapse edge, mirrored in the
   strip; add tooltips and shortcuts `Ctrl+0` (hide all) and `Ctrl+Shift+0` (collapse all)
   after checking for conflicts. Persist `appearance.panel_opacity` (55–100, default 92) and
   the per-panel visible state.
  Done: Tests: a click inside a covered rect never reaches the viewport (scene gizmo and
   selection rectangle); hide-all then restore returns the exact prior state of both panels;
   collapse-all and a single fold both round-trip; the opacity setting round-trips and repaints
   all three surfaces; the panel tops stay aligned with the ribbon during the animation (a
   frame test or a golden of the inset function); the split-view layout tiles only the
   uncovered area; no document write. Both themes and 55/92/100 % are checked by eye.
  `files: app/src/side_panels.rs, app/src/main.rs, app/src/document.rs, app/src/header.rs, app/src/view_cluster.rs, app/src/shortcuts.rs, app/src/strip.rs, crates/ui/src/settings.rs, crates/ui/src/theme.rs, crates/ui/src/icons.rs, crates/text/src/messages.rs` — `cd4db46`

- `[x]` **U67** variants of one tool — circle by centre and radius, by two points, by three points, tangent — live in a dropdown under the tool; a click always opens it; it closes on Esc, an outside click and a tab change; the pinned variant is a global setting.
  Why: The ten `DrawTool` values are siblings with their own icons, so the map cannot say
   «Круг» once and keep its input methods; the owner approved the F1 list (not the shelf, not
   repeat-last). The variant tables and the list anatomy are in `plan/notes/U67.md`, the
   metrics in `plan/notes/U71.md`.
  Shape: Add `variants` to `ToolSpec`; draw a caret when it is non-empty. Hold `open_tool:
   Option<ToolId>` in `Toolbars` — view state, not the document. Draw the list as an
   `egui::Popup`/`Area` at `Order::Foreground`, anchored to the cell and flipped to
   right-aligned at the window edge: 298 px, 30 px rows, header with the tool name and
   shortcut, optional section captions, rows with icon, label, shortcut and pin, no footer.
   Keyboard up/down/Enter, Esc closes; outside click and a tab change close. The pin writes
   `settings.ribbon.pinned_variants` (global `BTreeMap<ToolId, VariantId>`, default first); an
   unknown id falls back to the first. A plain click runs the pinned variant; the shortcut runs
   it without opening.
  Done: Tests: opening the list writes no document revision; Esc, an outside click and a tab
   change close it; Enter runs the highlighted variant; a plain click runs the pinned variant;
   an unknown pinned id falls back to the first; the list never leaves the window rect (both
   edge cases); the master shortcut runs the pinned variant with the list closed; the list has
   no footer. The existing draw tools are migrated to variants (line/polyline stay separate
   tools) and the old per-variant ribbon cells are gone.
  `files: crates/ui/src/toolbars.rs, crates/ui/src/settings.rs, crates/ui/src/icons.rs` — `b16dfb7`

- `[x]` **U68** the ribbon is three `match` tables; the approved map — tabs Эскиз, Модель, Мебель, Сцена, Вид and groups such as Создать, Изменить, Опорные, Размеры, Булевы — becomes one const spec rendered by one loop with the L3 metrics.
  Why: Adding a tool means a new arm in three matches; the map cannot be expressed (22 tools in
   Эскиз, namespaced ids, planned rows), and `columns()` is hardcoded per tab. The full map,
   the id convention and the metrics are in `plan/notes/U68.md`; the shared design is
   `plan/notes/U71.md`.
  Shape: Add `TabSpec { id, label, groups }`, `GroupSpec { id, label, tools }`, `ToolSpec { id,
   label, icon, family, shortcut, variants, state }` and `VariantSpec` in one `ribbon` module;
   stable namespaced ids (`sketch.create.line`). The renderer iterates the spec and measures
   the cell from the widest tab instead of a constant. Availability stays code
   (`enabled(context)`), the table holds order and labels; a `Planned` tool (no command yet) is
   skipped, so a tab with no live tool is not drawn. Adopt the metrics: 28 px tab row, 30 px
   tool row, 12 px caption band, 34×30 cells, 72 px open / 29 px collapsed; persist the open
   state; labels and hints go through `text`. This task keeps one cell per tool —
   variants come in U67.
  Done: The five tabs draw the live tools of the map; every implemented `ToolAction` sits in
   exactly one tool; a planned row is skipped and an empty tab is not drawn; ids are unique and
   stable across runs; the cell width is computed from the spec; the body is 72 px open and 29
   collapsed; tests cover the map (every action once, unique ids, computed columns, empty tabs,
   height) and the open state round-trips; the old `RibbonTab`/`ToolGroup` matches and their
   tests are gone.
  `files: crates/ui/src/toolbars.rs, app/src/main.rs, crates/ui/src/icons.rs, crates/text/src/messages.rs` — `2e71b9c`

- `[x]` **U69** the approved sketch map needs sixteen tools with no artwork — trim, extend, offset, fillet, chamfer, break, four construction tools, three dimensions and three booleans — and the ten existing contour icons must be re-inked in the draw role.
  Why: A zero-byte asset draws its label, so the ribbon at 22 px would read as text; the mock's
   glyphs are a starting point, not a specification. The names, meanings and composition rules
   are in `plan/notes/U69.md`, the role palette in `plan/notes/U70.md`.
  Shape: Draw under `assets/icons/contour/`: `trim`, `extend`, `offset`, `fillet`, `chamfer`,
   `break`, `construction-horizontal`, `construction-vertical`, `construction-parallel`,
   `construction-angle`, `dimension-linear`, `dimension-angular`, `dimension-radius`,
   `boolean-union`, `boolean-subtract`, `boolean-intersect`. Keep the 24 grid, ink inside
   3..21, 20–45 % coverage and the role inks from U70; add one `Icon` const per file and its
   README row; re-ink the ten existing contour files to the draw role; one emphasis per icon
   and no colour as the only signal.
  Done: Every new file rasterises non-empty at 16, 20 and 22 px, stays inside 3..21 and the
   coverage band, and contains only role inks; the theme table in `assets/README.md` and the
   `ALL` list move together; the empty-file fallback test still passes; both themes are
   reviewed at 22 px on the ribbon built by U68.
  `files: assets/icons/contour, assets/README.md, crates/ui/src/icons.rs` — `9a5a3d0`

- `[x]` **U70** icons are one white ink; the owner approved colour by semantic family — draw, modify, model, scene, view, danger — with a light-theme remap and a monochrome fallback below a 20 px raster.
  Why: ADR 0047 and ADR 0055, `assets/README.md` and `STYLE_GUIDE.md` §5 make one ink
   normative, so a coloured set is impossible without superseding them. The set must not grow a
   second file per theme: the master carries role inks and the rasteriser maps them to the
   active theme's ramp. The role table, the threshold and the settings field are in
   `plan/notes/U70.md`.
  Shape: Allow up to three role inks per file from a fixed table of literal hex values
   (validated by a test); tag each icon with its family; `icons.rs` maps each role hex through
   a `RoleRamp` for the active theme (dark or light), preserves the alpha silhouette and bakes
   the result into the texture. Add `appearance.icon_color { Auto, Always, Never }` from U71.
   At a raster under 20 px, or when the mode is `Never`, rasterise the alpha and tint it with
   the theme icon colour — today's path — so the same master serves both. Cache by `(uri, px,
   theme, mode)`. Disabled stays an alpha multiply; hover and press are one lighten step, not a
   second colour.
  Done: Tests assert the expected role colour is present in the uploaded pixels for every
   preset × theme; the alpha silhouette is byte-identical between dark and light; the mono
   fallback at 16 px equals today's tint path; no file carries a colour outside the role table;
   each role hue clears 3:1 against panel and ribbon. `assets/README.md`, `STYLE_GUIDE.md`
   §5/§7, `AUDIT.md` and the icon skill are updated in the same commit, and the existing files
   are re-inked.
  Decisions: ADR 0090 records the role inks and supersedes the one-ink clause of ADR 0047 and
   ADR 0055; the rasteriser and the tonal emphasis of 0055 stand.
  `files: crates/ui/src/icons.rs, assets/README.md, assets/icons/STYLE_GUIDE.md, assets/icons/AUDIT.md` — `87487c7`

- `[x]` **U71** the window draws one palette, and the owner approved three — P1 graphite·copper, P2 ink·azure, P4 slate·mint — each in a dark and a light variant, chosen in Settings with one accent override.
  Why: `theme.rs` holds one dark and one light `Palette`, and the settings store only keeps the
   accent, so a second look means a second palette file and a second code path. The owner wants
   three switchable looks and one Appearance page that also hosts the panel opacity (92 %
   default) and the icon-colour mode the icon pipeline (U70) reads. The shared design —
   palettes, tokens, metrics and behaviour — is in `plan/notes/U71.md`.
  Shape: Add `ThemePreset { GraphiteCopper, InkAzure, SlateMint }` with a display name and a
   dark and a light ramp; `apply_with` picks the preset's ramp for the active variant and
   leaves the accent override in place. Derive hover, pressed, line and disabled from the base
   tokens with `mix` so six ramps stay small and a new token costs one field per ramp. Store
   `appearance.palette` with `#[serde(default)]`; an unknown preset loads P1 and reports one
   notice in the status bar, never a panic. The Settings window gains an Appearance page: three
   preset cards with swatches, the accent picker, a panel-opacity slider (55–100, default 92),
   the icon-colour mode (auto/always/never, consumed by U70) and a Reset. No per-preset icon or
   asset files.
  Done: A test loops every preset × dark/light and asserts contrast: text/panel ≥ 4.5:1, dim ≥
   3:1, accent/surface ≥ 3:1, and each icon role hue against panel and ribbon ≥ 3:1. Switching
   a preset redraws the open window without restart or texture reload; the settings round-trip
   keeps preset, accent and opacity; an unknown preset and a corrupt settings file load P1 and
   report one notice; both themes of all three presets are checked by eye on the ribbon, the
   panels and the viewport chrome.
  `files: crates/ui/src/theme.rs, crates/ui/src/settings.rs, app/src/main.rs` — `c0d6edc`

- `[x]` **P11** the plan tool cannot take a bug: a session that fixes an entry in `## Bugs` has no verb that moves it into `## Now`, so it edits `plan/BACKLOG.md` by hand, which ADR 0085 forbids. Add `cargo xtask task take <ID> [--at top|end]` (default end): move an open `## Bugs` entry into `## Now` at the chosen place, keeping its text, fields and `files:` hint, in one validated write. Refuse a done task, an unknown id, a task already in `## Now`, and `--at top` while another task is in progress. Into an occupied `## Now` it changes no `STATE`; into an empty one it sets `STATE: task=` to the taken task, rewrites `## Next` and leaves `state=idle`. Tests: a bug moves with every line intact, taking it into an occupied `## Now` leaves `STATE` alone, taking it into an empty one makes it `STATE`, and a done or unknown task is refused.
  `files: state-contract/src/cli/write.rs, state-contract/src/edit.rs, state-contract/src/cli/mod.rs` — `9d63579`

- `[x]` **X31** an along-contour drag on a sub-millimetre segment panics: dragging a corner along a
  segment shorter than twice the clamp margin (2 µm) aborts the editor instead of clamping or
  refusing. Expectation: the corner stops at the segment's own ends, or the edit is refused with an
  error the user can read; a furniture project never crashes. Reproduced: a path with a 1 µm first
  segment and `move_corner_at(PathCorner::End(id 1), point(50, 0), CornerMove::Along(id 1))` panics
  in `f64::clamp` with `min = 1.0, max = 0.0`. Suspected cause: `Segment::clamp_to_extent` turns the
  1 µm margin into a parameter fraction by dividing it by the segment's length, so for a segment
  shorter than 2 µm the lower bound exceeds the upper; the document's `clamp_to_curve` computed the
  same fraction before S12, so the move inherited the defect unchanged. A 1 µm line is a legal
  document segment: `ContourSegment::line` refuses only a coincident pair. Tests: a drag along a
  1 µm line and along a 1 µm arc returns `Err` instead of panicking; a drag along a normal segment
  still stops one micrometre short of the far end.
  `files: crates/geom/src/segment.rs, crates/model/src/contour_edit.rs` — `2e4bf61`

- `[x]` **X22** a free corner drag on an arc makes a near-full circle: dragging the corner where an
  arc meets a line in *Free move* turns the arc into the long way round, and the draft draws a huge
  loop whose visible branch reads as a straight line through the joint and across the viewport.
  Expectation: a corner drag keeps the arc's class — a shallow arc stays shallow, a deliberate major
  arc stays major — and the draft never draws outside the figure. Suspected cause:
  `Arc::with_radius_through` picks the new centre on the side of the old arc's midpoint against the
  *new* chord and then returns the first direction whose midpoint is on that side. For a shallow arc
  a 1 mm corner drag rotates the new chord enough to move the old midpoint to the other side, so the
  test matches the major arc's midpoint and the sweep becomes ~360°. Reproduced with chord 100 mm,
  sagitta 0.5 mm (R 2500 mm, sweep -2.292°): a 1 mm corner drag yields sweep 357.731° and a sampled
  chain spanning x -2425..2575, y -4899..101 mm; the joints still meet, so the ring validates and
  Apply stores it. Introduced by X13 (`64c11d3`); S12 moved the maths, not the defect. Fix: choose
  the direction by its sweep magnitude against the old arc's — nearest |sweep|, tie broken by the
  old sign — and pass the old sweep into the rebuild; the centre side stays as it is. Tests: a
  shallow arc keeps a small sweep and its points stay inside the figure; a major arc stays major;
  the three existing `a_free_arc_end_*` tests stay green; a grip drag on a shallow arc keeps its
  class.
  `files: crates/geom/src/segment.rs, crates/ui/src/contour_grips.rs` — `8275ae9`

- `[x]` **X34** origin and pivot are separate concepts, and the code names, commands, card and schema must say so
  Why: origin (the local zero, named by Placement::translation) and pivot (the authored local
   offset, the Pivot field) are still one word in the creation API and in the panel card, so a
   general rebase can silently move a pivot and a panel's derived base corner is presented as
   an authored handle.
  Shape: P0 renames the origin vocabulary, Pivot to PivotLocal and the wire field to
   pivot_local with a serde alias; P1 makes rebase_origin a general operation that preserves
   both world vertices and pivot_world and adds origin_local/origin_world; P2 keeps a panel's
   pivot derived and zero; P3 splits the inspector into Origin and Pivot; P4 bumps the schema
   without moving the world; P5 writes ADR 0088 and corrects the decisions and domain docs.
  Done: every creation path names its origin, PivotLocal is the only pivot, rebase_origin
   preserves world vertices and pivot_world, set_pivot/center_pivot change only pivot_local,
   placement.world_zero changes only translation, a panel's pivot is read-only zero, old
   goldens load unchanged through the alias, ADR 0088 exists, cargo xtask ci is green.
  `files: crates/model/src/frame.rs, crates/model/src/placement.rs, crates/model/src/contour.rs, crates/model/src/project/object_cmds.rs, crates/model/src/project/node_cmds.rs, crates/model/src/project/panel_cmds.rs, crates/model/src/project/query.rs, crates/model/src/project/wire.rs, crates/model/src/project/frame_contract.rs, crates/engine/src/node_cmds.rs, crates/engine/src/session.rs, crates/ui/src/pivot_card.rs, crates/ui/src/placement_card.rs, crates/text/src/messages.rs, docs/decisions/0088-origin-and-pivot-are-different-points.md, docs/decisions/0026-the-manipulation-pivot-is-stored-node-data.md, docs/decisions/0082-the-local-zero-is-the-creation-anchor.md, docs/decisions/0083-a-panel-is-anchored-at-its-base-corner.md, docs/domain/document.md, docs/domain/geometry.md, docs/domain/panels.md, docs/domain/scene-file.md, crates/project/tests/golden/scene.z3l, PROJECT.md, AGENTS.md, plan/map.md` — `c250d09`

- `[x]` **X8** the scene stays dark in the light theme: with the workspace on *Light*, the viewport
  still clears to the dark chrome, the floor grid keeps its light-on-dark lines, and the rendered
  frame reads as a dark hole in a light window. Expectation: a theme change repaints the scene
  background, the grid and the non-material lines to the active variant at once, leaving the
  furniture's own material colours untouched, and switching back restores the dark values.
  Suspected cause: the frame background and the grid line colours are literals in `crates/scene`,
  and the shipped frame never gets them from the active `egui::Visuals` when `theme::install_with`
  changes. Tests: a light frame carries the light background and grid; switching variant changes the
  uploaded scene without touching the document revision.
  `files: crates/scene/src/lib.rs, crates/render/src/lib.rs, app/src/main.rs` — `eba2f51`

- `[x]` **X33** a drag on the UI scale makes the window jump and loses the scale
  Why: Dragging the UI-scale field makes the window jump between values: with the Settings
   window open on Appearance, pressing the scale field and moving the pointer slowly to the
   right scales the interface up, then throws it to 75 %, then up to 200 %, and the scale that
   is written to settings.json and restored on the next launch is whatever the oscillation
   ended on (75 % was seen). Measured: the drag is read as a point distance, and a scale change
   re-lays out every widget, so the same physical pointer position is a different number of
   points in the next pass — the drag adds its own rescaling as travel. Reproduced in a test
   that runs the real input pipeline (positions in points converted with the current scale,
   native density 1 and 2): the percentage ran 100, 101, 104, 105, 90, 87, 154, 171, 75, 200.
  Shape: The field measures the pointer's own motion, which no screen coordinate can disturb:
   the raw motion the platform reports when it has one (winit forwards its device motion as
   Event::MouseMoved), and otherwise the difference between two pointer places, each in the
   pixels of the scale it was measured at. The drag accumulates from the value the button went
   down on, including the trip egui counts before it calls a press a drag. The trips are kept
   so the number, and the percentage the control reports, are the ones the hand made.
  Done: Tests: a drag in the window's own pipeline climbs without ever falling back, with and
   without raw motion; the same physical travel on a 2x monitor moves the place-based path the
   same amount; the field tests still pass with a growing widget. Live: settings.json holding
   125 opens the window at 125 % with the 125 % preset selected, and a run leaves the file
   untouched.
  `files: crates/ui/src/scrub.rs, crates/ui/src/ui_scale.rs` — `7c01b95`

- `[x]` **U52** the UI scale is a scrubbable number with presets: the Settings slider becomes a numeric
  field that changes while the pointer is held and moved left or right, with the cursor hidden for
  the duration and only the horizontal delta read, plus buttons for 75, 100, 125, 150, 175 and 200.
  The same *hide the pointer, read the delta* rule applies to every numeric field that scrubs on a
  horizontal drag, so a value that resizes its own widget — the scale is the worst case — no longer
  chases the cursor. A typed value is clamped to the offered range and applied through
  `ctx.set_zoom_factor`; a preset applies exactly and draws as selected. Tests: a drag reads the
  delta and never the absolute pointer position; the value does not jump when the widget changes
  size under it; a preset sets its exact percent; a typed value outside the range clamps.
  Session notes: `ui_scale::show` is the only scale control; `Response::drag_delta` or
  `ui.input(|i| i.pointer.delta())` is the input to read, and `CursorIcon::None` hides the pointer.
  Find every scrubbing numeric field through `egui::DragValue` in `crates/ui/src`.
  `files: crates/ui/src/ui_scale.rs, crates/ui/src/settings.rs, crates/ui/src` — `929b780`

- `[x]` **U50** the panel header loses the count and gains a scene-side fold: the digit next to
  *Scene* and *Inspector* disappears — the tree and the card already say what they hold, and the
  number cost a document scan on every rebuild — and the fold chevron moves to the edge facing the
  viewport, so the left panel folds from its right and the right panel from its left. The collapsed
  strip keeps its icon and turned title, and the click, edge-double-click and outward-drag restore
  rules from U40 stay. Tests: neither header draws a count; a left panel's chevron sits at its right
  edge and a right panel's at its left; folding and restoring keeps the expanded width.
  Session notes: `panel_header` and `count_chip` in `app/src/main.rs` draw the current
  row; `node_count` is cached only for that chip. `PanelSide` already names which edge a panel sits
  on, so the chevron side follows from it.
  now: committing the finished header and running the gate
  `files: app/src/main.rs, crates/ui/src/theme.rs` — `873515c`

- `[x]` **U49** the interface speaks English and Russian: one typed message table behind a language
  switch, and no user-facing string left inline. A new `crates/text` (L0, no dependencies, registered
  in the layer map and `PROJECT.md` in the same change) holds `Lang::{En, Ru}` and one `Message`
  variant per string; `Message::text(self, lang) -> &'static str` reads a `&[&str; Lang::COUNT]`
  table, so adding a third language changes `Lang` and turns every missing translation into a
  compile error instead of an English fallback. Every call site in `crates/ui` and
  `app` draws through that table: the header, the ribbon tabs, group captions and button
  captions, the scene tree context menu, all inspector cards and section titles, the status bar,
  the file and modal dialogs, and the argument messages of `PanelDiagnostic`
  (`crates/ui/src/panel_card.rs` `diagnostic_message` moves into the table and stops being a
  `String` builder where the variant carries no argument). `CommandSpec::label` becomes a
  `Message` too — all 48 specs — so the palette (U47) and any future CLI or assistant print the
  same words; the `id` stays the identity and is never translated. Russian needs real plurals, so
  a counting message is a constructor rather than one format string: `Message::more(n)` and the
  like pick one/few/many themselves. The language is workspace settings, never document data: it is
  chosen in the U41 *Settings* window, applies at once, and a saved `.fcs` never carries it. A name
  the editor generates on its own — `{} body`, `{} drawing` — is fixed in the language that created
  it, and switching the language never renames a node; that rule goes into ADR 0067 with the rest.
  Not translated: command ids, `FurnType` numbers, material and node names, `mm`, and the
  `thiserror` messages of `model`, `units` and `project`, which stay English for logs and tests and
  are mapped to a `Message` at the UI boundary instead of being shown raw. Tests: every `Message`
  variant is non-empty in both languages; a missing language cannot compile; every command spec
  label resolves in both languages; switching the language redraws the header, the ribbon and a
  card without touching the project revision or the undo stack; a scene saved in Russian loads in
  English with its node names unchanged; the longest Russian ribbon caption fits the 48 pt labelled
  button of U39 without clipping. Session notes: `Lang` is a plain enum and the table is
  `const`, so `crates/text` needs no serde, no `egui` and no file I/O — it is data, like
  `units`. The 48 labels are the `CommandSpec::new` calls in
  `crates/engine/src/commands.rs`; `label()` is read in `crates/ui/src/toolbars.rs`,
  `crates/ui/src/lib.rs` and `app/src/header.rs`. Existing inline strings are ~530 in
  `crates/ui` and ~200 in `app`; `theme::PRODUCT_NAME` and the logo stay as they are.
  Do this after U39–U48 so the labels stop moving, and before M8/M9, which add hardware, cutting
  lists and CNC text on top of the same surface. A future move to per-language files (a translator
  working outside the repository) reuses `Message` as the key, so this does not lock the format.
  `files: crates/ui/src, app/src, xtask/src/main.rs` — `c027309`

- `[x]` **U46** the icon set catches up with the new surfaces: the header, the ribbon groups, the
  viewport bar and the split layout get their drawings under `assets/icons`, so no chrome surface
  is left as a text fallback. New: `view/orbit`, `view/pan`, `view/zoom`, `view/layout`,
  `view/shaded-edges`, `view/wireframe`, `view/xray`, `view/translucent`, `view/sliders`,
  `view/front`, `view/top`, `view/right`, `view/axon`, `actions/command` for the palette, plus the
  remaining `actions` files the header and the settings use. Each follows `STYLE_GUIDE.md` and `assets/README.md`, gets its README row, its
  button and the existing footprint/coverage test, and a shared drawing stays two files per theme.
  The tree's four `actions` toggles (`visible`, `hidden`, `lock`, `unlock`) are part of this task and
  are needed by U48.
  A placeholder that is still empty keeps the text fallback, so this task can land in slices without breaking a surface.
  Session notes: the `window` theme and `actions/{file-save,undo,redo,settings}` are drawn;
  `assets/README.md` lists both. `crates/ui/src/icons.rs` guards every non-empty file with the 24-grid,
  footprint and coverage tests; `Theme::ALL` and the uri count (`56`) move together with a new icon.
  `files: assets/icons, crates/ui/src/icons.rs` — `21a2d6a`

- `[x]` **U48** the tree gains the eye and the padlock: every row of the scene tree carries a
  visibility toggle and a lock toggle, drawn at 16 pt and revealed on hover or when the flag is set,
  and both are session state keyed by node `Id` — no command, no schema, no undo entry (ADR 0065).
  Hiding a row hides its whole subtree from the viewport: the scene builder skips a hidden node, and
  picking skips it too, so a hidden node cannot be selected by a click while the tree can still show
  it as hidden and restore it. Locking a row keeps it drawn and selectable but refuses a gizmo drag
  and a destructive command, and the status bar says which node is locked; the refusal happens in the
  shell before a dispatch, because it is a guard on a gesture rather than a document rule. Both sets
  are pruned like the open containers, so a deleted or undone node never leaves a stale flag, and an
  *Isolate* / *Show all* pair in the tree's context menu covers the common case of focusing on one
  assembly. Tests: hiding a container hides its children from the frame but not from the tree;
  picking returns nothing for a hidden node; a locked node still selects and still resists a drag and
  a delete; a deleted node's flags are dropped and an undone deletion starts visible and unlocked;
  the flags survive a selection change and die with the session.
  Session notes: `Editor` owns `open: HashSet<Id>` in `crates/ui/src/lib.rs` and prunes it in
  `retain_open`, which is the shape to copy for `hidden` and `locked`; `scene_build::evaluate` in
  `app/src/scene_build.rs` is where a skipped subtree disappears, and
  `mesh_pick::pick_scene` plus `scene_gizmo::pick` are where picking must agree. `icons::actions`
  already declares `VISIBLE`, `HIDDEN`, `LOCK`, `UNLOCK` as zero-byte placeholders, so the buttons
  draw their text label until U46 fills them.
  `files: crates/ui/src/scene_tree.rs, app/src/scene_build.rs` — `6b5c502`

- `[x]` **X32** the cross on a tab does not close it, the File menu offers no Close and no Exit, the active tab is barely distinguishable and the new-scene button is a text label
  Done: the cross closes its tab (a click on the cross is a close, a click on the body
   activates), File carries Close tab and Exit (Exit asks once when any scene has unsaved
   changes), the active tab draws an accent bar and an accent-tinted fill, and the new-scene
   button draws assets/icons/actions/add.svg instead of its label; a test proves the cross wins
   over the body and the two File entries land in the right path
  `files: app/src/header.rs, app/src/file_menu.rs, app/src/main.rs, assets/icons/actions/add.svg` — `71a636f`

- `[x]` **U45** several scenes open at once: the tab row in the header holds one tab per open file,
  each with its own session, undo history, selection, camera and dirty marker, and activating a tab
  swaps the whole workspace without touching any `.fcs`. Closing an unsaved tab asks first, closing
  the last one leaves an empty *Untitled* scene, and *Save*, *Undo* and *Redo* in the header act on
  the active tab only. This is the one task in the set that changes an architecture boundary rather
  than a look: `Session`, `Editor`, `EvaluationCache`, `FileMenu` and the gizmo state must move from
  fields of the application into one `Document` per tab with its own renderer target, so it gets a
  plan of its own and lands last. Tests: a tab keeps its own undo stack and dirty flag; switching
  tabs restores the selection and the camera; a close with unsaved changes asks and a discard drops only that tab.
  Plan (approved by the owner 2026-11-09; not started): `app/src/tabs.rs` is the pure
  policy — `TabId`, `Tabs` with the order, the active tab, `activate`, and `close` returning
  `CloseOutcome { Closed, NeedsConfirmation, LastTab }` — testable without a window or a GPU like
  `view_layout`. `app/src/document.rs` holds the scene-bound payload: `Session`, `Editor`,
  `TruckKernel`, `EvaluationCache`, `SceneFrame`, `scene_revision`, `Layout` (its cameras),
  `home_camera`, `renderer`, `texture_id`, `FileMenu`, `PreservedSections`, the gizmos, `highlighted`,
  `selected_chains`, `uploaded_preview`, `node_count` and `last_error`; `sync_scene`, `upload_scene`,
  `viewport` and the `apply_*` handlers move onto it. `Z3LApp` stays the shell: the tabs, the
  settings and store, Settings/Home, the palette, the panel folds, the viewport cluster, the transform
  mode and the pointer. Every tab registers its own `TextureId` from its own `TextureView` and a close
  calls `Renderer::free_texture` for that id; the last close leaves one empty *Untitled*, never zero.
  `header.rs` gains the tab row and the `ActivateTab` / `NewTab` / `CloseTab` actions, and the dirty
  close reuses the `FileMenu` confirm dialog. Owner decisions: *Open* and *New* open a new tab and
  re-opening a path already open activates that tab instead of a second copy; the split layout travels
  with the tab because it already owns the cameras. Four commits: (1) `tabs.rs` and its tests with no
  behaviour change; (2) extract `Document` at one tab, all tests green; (3) the tab row, activation,
  close and per-tab textures; (4) ADR 0081, the map row, the plan close and the gate.
  `files: app/src/main.rs, app/src/file_menu.rs` — `c6d3836`

- `[x]` **S22** `main.rs` keeps the frame loop and gives up its chrome — rules: B1, B4, B8, H5.
  Why: after S21 the file is ~1980 lines, and four chrome pieces each have their own reason to change:
  the status bar (`StatusInfo`, `StatusOut`, `status_state_ui`, `apply_status`, `hint`, `rule`), the
  folding side panels (`PanelHead`, `side_panel`, `panel_header`, `count_chip`, `collapsed_strip`), the
  ribbon-band geometry (`strip_rect`, `strip_area`, `uncovered`, `fit_uncovered`, `view_region`) and
  the shortcut readers (`Shortcuts`, `take_shortcuts`, `take_drawing_shortcut`) — F1, B4.
  Shape: they move to `app/src/status_bar.rs`, `side_panels.rs`, `strip.rs` and
  `shortcuts.rs`; `main.rs` 1980 -> ~1460, and U45 then takes `viewport` (635) onto `Document` and
  leaves the shell near 800.
  Done: suite unchanged (the same 34 tests, 14 of them left in `main.rs`); each module states
   what it draws or reads and carries `//! Changes when:`; the `plan/map.md` rows for the
   status bar, the folding panels, the split views, the ribbon and the scene tree name the new
   files. Measured: `main.rs` 2608 -> 2037 production and 859 -> 265 test lines;
   `status_bar.rs` 287, `side_panels.rs` 159, `strip.rs` 114, `shortcuts.rs` 82 production
   lines, no ceiling of `plan/refactor.md` §3 crossed.
  Commits: one move.
  `files: app/src/main.rs, app/src` — `a543599`

- `[x]` **S21** the shell's Home surface moves out of `main.rs` — rules: B4, B8, H2, H5.
  Why: `home_surface` is one 632-line function inside `impl Z3LApp` (1620 lines, 40 fields),
  four times B4's 150-line function ceiling (F1).
  Shape: `home_surface` becomes a free function in `app/src/home.rs` (~640) over the state
  it reads, called from `ui()`; `main.rs` 2609 -> ~1980.
  Done: the existing Home tests move unchanged; `home.rs` states that it draws the start surface and
  returns one action, that it never touches the document, and `//! Changes when:`.
  Commits: one move.
  `files: app/src/main.rs, app/src` — `c83ace5`

- `[x]` **S20** `ui/contour_edit.rs` gives the drawing draft its own module — rules: B1, B4, B8.
  Why: 1112 production lines in one file cover two operations: editing an existing contour
   (`ContourEdit`, `ContourTarget`, `ContourDraft`, `ContourEntry`) and drawing a new one
   (`DrawTool`, `DrawDraft`, 425-1112) — a new draw tool and a new grip rule reopen one file,
   which is the crossing the audit measured beyond the filed findings.
  Shape: `DrawTool` and `DrawDraft` with their impls move to `crates/ui/src/draw.rs` (~690);
  `contour_edit.rs` 1112 -> ~425; `lib.rs` re-exports `DrawTool` and `DrawDraft` so the shell changes
  at most one `use`.
  Done: the draft tests move unchanged; both headers cite the decisions they implement (ADR 0048,
  0052, 0076, 0077) and state `//! Changes when:`.
  Commits: one move.
  `files: crates/ui/src/contour_edit.rs, crates/ui/src/lib.rs` — `ecf924f`

- `[x]` **S19** `crates/ui/src/lib.rs` becomes a re-export surface and `Editor` splits by mode — rules:
  B1, B3, B4, B5, B8.
  Why: 1085 production lines with `impl Editor` at 966, 18 fields and 60 public methods: four
   pointer modes, ribbon state and eight cards in one impl (F2, B4, B5).
  Shape: the `Editor` type and its state move to `crates/ui/src/editor/mod.rs`; the methods
   split by what they own — `selection.rs` (select, enter and exit a level, `retain_open`),
   `mesh.rs` (the mesh edit mode), `contour.rs` (the contour edit mode and its grips),
   `drawing.rs` (the draft and its commit), `creation.rs` (armed container, primitives, panels,
   assemblies, cameras, lights) and `cards.rs` (`show_scene_tree`, `show_card`, `run_action`);
   `lib.rs` 1085 -> ~150 and holds `mod` and `pub use` only (B3).
  Done: suite unchanged apart from paths and `use` lines (T1); the crate header still states the layer
  and that the UI dispatches and never writes the document; every new header names its mode and
  `//! Changes when:`; no module over 600 lines.
  Commits: one move; T2's sibling test files are optional and never in the same commit.
  `files: crates/ui/src/lib.rs, crates/ui/src` — `bc3b179`

- `[x]` **S18** `ui/lib.rs`'s `Editor` gives up the document rules it holds — rules: C7, D1, B1, H2.
  Why: three document rules live inside the UI's edit session (F2): `placement_in_parent` repeats the
  model's frame composition, `NEW_PANEL_LENGTH_MM`/`NEW_PANEL_WIDTH_MM` (600 x 400) are a document
  default held in the UI, and `resolve_viewport_pick`, `creation_target` and `child_containing` are the
  picking and creation-target rules (C7: the UI never holds a document default).
  Shape: `placement_in_parent` becomes `Project::placement_in_parent` beside `world_placement`
   in `crates/model/src/project/query.rs`; `default_panel_size` becomes
   `PanelCreate::default_nominal_size` in `crates/engine/src/panel_cmds/panel.rs` and the UI
   asks it; the pick and target helpers move to `crates/ui/src/target.rs`. Measured:
   `ui/lib.rs` 1158 -> 1085 production lines, `target.rs` 75, `impl Editor` still 966, so S19
   follows.
  Done: a model test for a rotated parent and for the root's identity frame; a created panel is still
  600 x 400; suite unchanged; the palette builds the same params.
  Commits: one move.
  `files: crates/ui/src/lib.rs, crates/model/src/project/query.rs, crates/engine/src/panel_cmds/panel.rs` — `cbc253e`

- `[x]` **S17** `render/lib.rs` gives up the vertex builders — rules: B1, B4, B8.
  Why: after S16 the file was 1136 production lines (`2c183d4`) and still held the CPU-side
   builders (`edge_geometry`, `shadow_geometry`, `world_vertices`, `flat_vertices`,
   `grid_vertices`, `polyline_vertices`, `mesh_centre`, `stencil_slot`, `edge_color`,
   `sort_back_to_front`).
  Shape: they moved to `crates/render/src/geometry.rs` (433 production lines); `render/lib.rs`
   1136 -> 742 and `impl ViewportRenderer` stays at 421, so both the file and the impl clear
   B4's ceilings (1000, 800).
  Done: suite unchanged; `geometry.rs` states that a builder reads frame data and writes vertices,
  never a device, and names the units it works in (H1, H2, H6).
  Commits: one move.
  `files: crates/render/src/lib.rs` — `1f361e1`

- `[x]` **S16** `render/lib.rs` gives up the pipelines and the GPU buffer helpers — rules: B1, B4, B8, H2.
  Why: 1446 production lines (F5) mix the renderer with eleven pipeline constructors, the depth-state
  builders and the buffer wrappers, so a shader change and an upload change reopen one file.
  Shape: `create_triangle_pipeline`, `create_line_pipeline`, `create_shadow_pipeline`, the
  `*_depth_state` builders, `face_target`, `vertex_layout`, `FACE_DEPTH_BIAS` and the stencil constants
  move to `crates/render/src/pipelines.rs` (~300); `GpuMesh`, `GpuLineList`, `GpuTriangles`,
  `line_list`, `triangle_list` and `clamp_size` move to `crates/render/src/gpu.rs` (~180);
  `render/lib.rs` 1446 -> ~1000.
  Done: suite unchanged; `pipelines.rs` states the depth, blend and stencil contract it encodes and
  `gpu.rs` states that it owns device objects and no frame data (H2, H6).
  Commits: one move.
  `files: crates/render/src/lib.rs` — `2c183d4`

- `[x]` **S15** `scene/lib.rs` gives up the camera and the ray — rules: B1, B4, B6, B8, H2.
  Why: 1277 production lines and 82 public items in one file cover the camera and its projection, the
  ray, picking, the grid, the lights, the contact shadows and the frame (F5).
  Shape: `Camera`, `Projection`, `FixedBasis`, `CameraError`, the fov, pitch and distance constants and
  the projection helpers move to `crates/scene/src/camera.rs` (~600); `Ray`, `ray_segment`,
  `ray_triangle`, `ray_hit_drawable` and `ray_hit_polyline` move to `crates/scene/src/ray.rs` (~180);
  `scene/lib.rs` 1277 -> ~520 (grid, lights, shadows, drawables, `SceneFrame`), under the ceiling, so
  no further split is filed.
  Done: suite unchanged; `scene/lib.rs` re-exports every moved name; both headers state millimetres,
  radians, near and far planes and the pick radius tolerance (H2).
  Commits: one move.
  `files: crates/scene/src/lib.rs` — `7372e80`

- `[x]` **P10** the gate follows the links the plan relies on
  Why: The gate checks that a hint names a path and that a map row names a file, and nothing
   else: five closed tasks point at files a later move deleted (`xtask/src/task.rs`,
   `geom/region.rs`, `panel_cmds.rs`), S14's own arithmetic disagrees with the tool's report
   (547 and 172 against 574 and 212), `plan/refactor.md` still offers `geom/region.rs` as B1's
   example, S20 cites an F10 the audit never filed, `plan/questions.md` is read by nothing, and
   `base` may be any ancestor, so a plan can describe a tree a hundred commits old and stay
   green.
  Shape: Every `files:` hint names a path that exists, closed entries included; a closed
   entry's ADR citation names a decision in `docs/decisions/`; `STATE:` carries only its six
   keys; `plan/questions.md` and `plan/debt.md` carry no status marker and no `STATE:` line,
   because they are not the plan; `state=idle` with `base` behind `HEAD` passes only when every
   commit in between touched `plan/` and nothing else.
  Done: The five dead hints point at the code that holds the work now; S14's numbers and B1's
   example are what the tree says; the plan stays green through `cargo xtask ci`; one test per
   rule.
  Commits: five: the repair path, the missing verbs, the hint splice, the links, the section
   rewrite.
  `files: state-contract/src/lib.rs, state-contract/src/validate.rs, state-contract/src/git.rs, plan/refactor.md, plan/BACKLOG.md, AGENTS.md` — `e353f02`

- `[x]` **S14** `engine/panel_cmds.rs` gives up its banding commands — rules: B1, B4, B6, B8.
  Why: 1143 production lines and 21 commands in one file with no test module, 547 of them banding
  (`panel.edge_banding.*`, `panel.corner_banding.*`, `panel.ring_banding.*`, `panel.corner.*`,
  `panel.bow.*`, lines 596-1142) — B4's ceiling and B6's public surface at once.
  Shape: the ten banding commands move to `crates/engine/src/panel_cmds/banding.rs`; the eleven
   that remain divide by value family into `panel.rs` (creation, outline, name, size, material)
   and `machining.rs` (the four records), because `mod.rs` holds declarations and re-exports
   only (B3) and 580 lines of logic is not one family (B1); `panel_cmds/mod.rs` re-exports
   every id and spec, so the `COMMANDS` table in `commands.rs` keeps its paths; `panel_cmds`
   1143 -> mod.rs 44 + panel.rs 411 + banding.rs 574 + machining.rs 212 production lines (1241:
   every new module carries its own header and imports), none past 600.
  Done: the registry test still finds every id; suite unchanged; `mod.rs` holds declarations and
  re-exports only (B3) and `banding.rs` states its one reason to change (H5).
  Commits: one move.
  `files: crates/engine/src/panel_cmds/mod.rs, crates/engine/src/panel_cmds/panel.rs, crates/engine/src/panel_cmds/banding.rs, crates/engine/src/panel_cmds/machining.rs` — `4e6d535`

- `[x]` **P9** the tool documents itself — rules: B1, C7.
  Why: the contract is written three times (`AGENTS.md` §1/§6.1, `templates/AGENTS.section.md`, the
  crate README), `plan/state.conf` does not exist although a second project needs its layout, and the
  usage blocks are hand-written.
  Shape: `cli::Config` with defaults (`runner`, `decisions`, `notes`) overridable from
  `plan/state.conf`; `agents` prints the embedded `templates/AGENTS.section.md` with the placeholders
  filled, `init` scaffolds a plan that passes the gate; `AGENTS.md` and the root `README.md` keep the
  invariants and point at the tool instead of repeating it.
  Done: a fresh `state-contract init` in an empty directory passes `check`; `agents` prints the
  section with the project's runner; `AGENTS.md` loses the duplicated command list; suite and
  `cargo xtask ci` green.
  Commits: one.
  `files: state-contract/src/main.rs, state-contract/README.md, AGENTS.md` — `c27002f`

- `[x]` **P8** the plan tool is one crate a project imports, not code in `xtask` — rules: B1, B3, B7, C7.
  Why: the write verbs, `list`, the agent form (`--md`/`--paths`), the code facts and the ADR index
  check live in `xtask` — 1 500 lines a second project would have to copy — while the crate that owns
  the format exposes only three read commands and two hand-written usage blocks that already differ.
  Shape: `state-contract/src/cli/` gains `table` (a `Command` list that drives dispatch, `--help` and
  `help <verb>`), `read` (status, dashboard, task, list, `--md`, `--paths`), `write` (the ten verbs),
  `facts` (production and test lines, the last commit, the ADR titles) and `docs`; the crate's own
  binary runs the whole table, and `xtask` keeps only its product rules (`layers`, the C-vendoring
  check, the `ci` step list) registered into the same table.
  Done: `cargo xtask <every command it has today>` prints the same output; `cargo xtask help` and
  `cargo xtask help task` are generated from the table; `cargo run -p state-contract -- help` lists
  the same commands minus the product ones; `xtask/src` holds no plan logic; the suite moves with the
  code and `cargo xtask ci` is green.
  Commits: one or two.
  `files: state-contract/src/main.rs, state-contract/src/lib.rs, xtask/src/main.rs` — `123afcb`

- `[x]` **P7** the gate checks the plan it already parses — rules: B1, C7.
  Why: `plan/map.md` is unchecked although a stale row sends a reader to a file that no longer exists;
  `## Next` in `plan/STATUS.md` is the first prose a session reads and can name another task than
  `STATE`; a debt tag with a typo silently drops out of the task report's selection; the ADR index can
  miss a new decision.
  Shape: `validate.rs` gains three checks — a map row naming a path that does not exist (only
  `.rs`/`.md`/`.toml` tokens and existing directories count), the first task id of `## Next` equal to
  `STATE: task=`, and every debt tag declared in the `Tags:` line; `xtask docs` compares
  `docs/decisions/README.md` with the files it indexes.
  Done: each check has a fixture that fails and the current plan still passes; `cargo xtask ci` green.
  Commits: one.
  `files: state-contract/src/validate.rs, state-contract/src/lib.rs, xtask/src/main.rs` — `5df8549`

- `[x]` **P6** the agent writes the plan through the tool, never by hand — rules: B1, B8, C7.
  Why: 194 commits touched `plan/BACKLOG.md` by hand, and a close is five edits — the marker, the
  hash, the move to `## Done`, `STATE` and deleting `SESSION.md` — each one a chance to break the
  order the gate enforces.
  Shape: `state-contract/src/edit.rs` splices line ranges in `plan/BACKLOG.md` and `plan/STATUS.md`,
  so a command rewrites only its own lines and the rest of the file stays byte-identical;
  `xtask task add|start|set|step|note|close|reopen|drop` and `xtask state set` build the new text,
  validate it with the gate in memory and write it through a temp file and a rename. Every verb takes
  `--dry-run` and prints its diff; `plan/.lock` keeps two writers apart.
  Done: each verb has a test that a refused command writes nothing; a round-trip test proves
  `parse(edit(parse(x)))` and that untouched bytes stay; `AGENTS.md` says the plan is written only
  through `cargo xtask`.
  Commits: one per verb family.
  `files: state-contract/src/parse.rs, state-contract/src/task.rs, xtask/src/main.rs` — `a35f3d5`

- `[x]` **P5** a session start needs no reasoning the tool can do — rules: B1, B7, C7.
  Why: `status` drops `resume:` and prints no interrupted flag, so `AGENTS.md` §1.1 case 1 makes the
  reader compare `base`/`HEAD` and inspect `steps` by hand; `task` prints only its own note, so
  research on another task that touched the same files is invisible; there is no way to enumerate
  tasks, the report does not say how many debt or question entries it filtered out, and a done task
  does not say which commit closed it. `next:` is also computed for a task outside `## Now`, where it
  means nothing.
  Shape: `Summary` carries `interrupted`, computed once in `check_with` (the dashboard stops deriving
  it); `render` prints `goal`, `resume` and the flag. `TaskView` gains `related` — other tasks' notes
  whose text meets the same `touches` needles — and `closed` (hash, date and subject of a done task).
  `xtask task list` filters by section, status, phase and text; the human and `--md` forms print how
  many entries were filtered out; `next` is `None` outside `## Now`; `state-contract` denies the
  panic lints at the crate root.
  Done: a session start prints `interrupted: yes` and `resume:` while the note has open steps; another
  task's note that names one of this task's files appears under `RELATED`; `list --phase X
  --status open` prints one line per task; the report says `+N other entries (--all)`; a done task
  shows `closed:`; the suite covers each; `cargo xtask ci` green.
  Commits: one or two. `[x]` `c884b81`
  `files: state-contract/src/lib.rs, state-contract/src/task.rs`

- `[x]` **P4** `cargo xtask task` prints one task in full — rules: B1, B7, C7, C10.
  Why: starting S14 costs `status`, then a grep of `plan/BACKLOG.md`, `plan/map.md`, `plan/debt.md`,
  `docs/decisions/` and `git log`, plus the production-line loop in `plan/refactor.md`; the gate
  already parses every one of those files, so the reads are one command's work, not the agent's.
  Shape: `state-contract` parses the labelled fields of an entry (`Rules`, `Why`, `Shape`, `Done`,
  `Commits`), reads a per-task note `plan/notes/<ID>.md`, and renders one task as a block a human
  reads (`task`, and `dashboard --task <ID>`); `xtask` adds what the plan does not carry — production
  and test lines per hinted file, the last commit that touched it, the ADR titles — and an agent
  form (`--md`, `--paths`) that needs no grep. The gate checks a note's id, staleness and budget.
  Done: `cargo xtask task S14` prints the entry with its fields, both files' line counts and last
  commits, the map row, matching debt, the ADRs, the note and the next task; `--md` carries no box
  drawing and `--paths` one path per line; a note for an unknown or finished task fails `plan`;
  `status` prints the lead sentence instead of the whole entry; the suite covers the new parse.
  Commits: one. `[x]` `7df9401`
  `files: state-contract/src/lib.rs, state-contract/src/parse.rs, xtask/src/main.rs`

- `[x]` **S13** `model/contour_edit.rs` splits into corner moves and shape frames — rules: B1, B4, B8.
  Why: after S12 the module is ~1280 lines, over B4's ceiling, and holds two reasons to change: moving
  a corner of any ring (`CornerMove`, `move_corner*`, trim and split, `PathCorner`) and the constrained
  drags of a tagged figure (`CircleFrame`, `RectangleFrame`, `PolygonFrame`, `ArcFrame` and the numeric
  setters, ADR 0073, ADR 0075).
  Shape: the four frames and their drags and setters move to `crates/model/src/contour_frames.rs`;
  `contour_edit.rs` keeps `CornerMove`, the error, `impl Path`'s corner moves and `impl Contour`.
  Done: suite unchanged; both headers name the constraint they enforce (free or along the picked
  segment; a tagged figure keeps its own) and their `//! Changes when:`; the `plan/map.md` row for
  contour edit math names both files.
  Commits: one move.
  Measured: 1481 -> 811 (`contour_edit.rs`) + 707 (`contour_frames.rs`) production lines, both under
  the ceiling though neither reaches the 600 target, because the shared corner machinery
  (`with_corner`, `geometry_arc`, `distance`, `SUPPORT_TOLERANCE`, `Path::position`/`replaced`) has one
  definition in `contour_edit.rs` and is `pub(crate)` instead of copied. The tests stayed in
  `contour_edit.rs` (T2 forbids mixing a test move into a logic commit); they reach the moved code
  through `Path` and the frame values, so only the two private `RectangleFrame` axes widened to
  `pub(crate)`.
  `d8864be`
  `files: crates/model/src/contour_edit.rs, crates/model/src/contour_frames.rs`

- `[x]` **S12** `model/contour_edit.rs` stops computing the trigonometry `geom` already owns — rules:
  D1, D2, B8, H2, H4.
  Why: 1572 production lines with 27 `millimetres_f64`/`radians_f64` conversions and its own
  `arc_with_radius`, `arc_between`, `arc_midpoint`, projection (`clamp_to_curve`) and split
  (`split_document`), although `geom` has `Arc::with_start_point`, `with_end_point`, `split_at`,
  `Line::split_at`, `nearest_on_support` and `from_endpoints_sagitta` (F3); `model/contour.rs` still
  calls itself the only place a segment becomes millimetres.
  Shape: the arc-from-radius, arc-between, projection and split maths become free functions beside the
  segments in `crates/geom/src/segment.rs`, each taking its tolerance as an argument (D2);
  `contour_edit.rs` keeps the `Length`/`Degrees` conversion at the call and computes nothing
  (conversions 27 -> ~8), 1572 -> ~1280. The `model/contour.rs` header states that the document
  converts once at its edge and that the maths lives in `geom`.
  Done: every contour-edit test passes unchanged; if a test disagrees with the `geom` formula, stop and
  file an `X` task instead of bending the test (§12); `cargo test -p model -p geom`.
  Commits: one move.
  Measured: `geom/segment.rs` grew 701 -> 875 production lines and holds `Arc::with_radius_through`,
  `Arc::through_ends`, `Arc::sweep_to`, `Arc::midpoint`, `Segment::clamp_to_extent`,
  `Segment::support_point_within` and `point_on_circle`; `contour_edit.rs` drops 1571 -> 1481 and keeps
  no cos, sin or split trigonometry. The conversion target was optimistic: 25 -> 21
  `millimetres_f64`/`radians_f64`, and the 21 that remain are all the document edge §4.3 requires (the
  rectangle half-extents, a length ratio, the radius argument of an arc rebuild, `geometry_arc`). The
  339 model and 97 geom tests pass unchanged; the move exposed X31 and did not fix it.
  `[x]` `392ebff`
  `files: crates/model/src/contour_edit.rs, crates/geom/src/segment.rs`

- `[x]` **S11** `geom/region.rs` becomes the general boolean alone — rules: B1, B3, B4, B8, H4.
  Why: after S10 the file is ~1120 lines and still mixes the ring model `Region` with the boolean
  algorithm, so a change to "what a region is" and a change to "how sets combine" reopen one file.
  Shape: `Region`, `RegionSamples`, `RingKind`, `RegionError`, the area, containment and validation
  helpers and `loop_to_contour` move to `crates/geom/src/ring.rs` (~450); what remains is the one
  named algorithm, renamed `crates/geom/src/boolean.rs` (~700, inside B4's 600-1200 band); `geom/lib.rs`
  keeps every public path.
  Done: suite unchanged; `boolean.rs` cites the method it implements and the sweep it does not do
  (self-intersection, tolerance), with `//! Changes when:` (H4, H6); the `plan/map.md` row for planar
  regions points at `ring.rs` and `boolean.rs`.
  Commits: one move; the rename is part of the move, not a separate edit.
  `7f1bc27`
  `files: crates/geom/src/boolean.rs, crates/geom/src/ring.rs, crates/geom/src/lib.rs`

- `[x]` **S10** `geom/region.rs` gives up the exact rectangle booleans — rules: B1, B4, B8, H2.
  Why: 1660 production lines, the largest geometry module, holds two unrelated layers (F5): the exact
  orthogonal boolean (`Rect`, `RectError`, `total_area`, `union_rects`, `subtract_rects`,
  `connected_count`, `regions_from_rects` and its loop tracer, 432-980) and the general contour
  boolean over `Region` (981-1660).
  Shape: the rectangle layer moves to `crates/geom/src/rect.rs` (~570) with its tests; `region.rs`
  1660 -> ~1120; `geom/lib.rs` re-exports `Rect` and the rectangle functions.
  Done: the 23 rectangle tests move unchanged (T1); `rect.rs` holds 575 production lines, `region.rs`
  drops 1660 -> 1126, the moved block and the moved tests are byte-identical, and the 62 geom tests
  pass unchanged; `rect.rs` states that a corner is a point and never a sample, that its arithmetic
  is exact, and its `//! Changes when:` (H2, H4); the `plan/map.md` row and ADR 0043 name both files.
  `186a5bc`
  `files: crates/geom/src/boolean.rs, crates/geom/src/lib.rs`

- `[x]` **S9** `geom/contour.rs` keeps the ring and gives the segment family its own module — rules:
  B1, B4, B8, H2, H5.
  Why: 1046 production lines crossed B4's 1000-line ceiling and the file held two value families with
  74 public items between them: `Line`, `Arc` and `Segment` with their impls (108-775) and the ring
  `Contour` with its operations (776-1046).
  Shape: `Line`/`Arc`/`Segment`, their impls and the private `positive_angle` moved verbatim to
  `crates/geom/src/segment.rs` (1046 -> 701 production lines); `ContourError`, `Contour`, the joint
  tolerances and the sampling caps stayed in `contour.rs` (1046 -> 374); `EPSILON`,
  `SUPPORT_TOLERANCE` and `MAX_ARC_EXTENSION` moved with the code that reads them; `geom/lib.rs`
  re-exports both modules and now also `MAX_ARC_EXTENSION`, which a model doc link already named.
  Done: 97 geom tests pass with one `use` line added for the constants the test module used to inherit
  (T1, B8); both headers state their family, millimetres and radians, the tolerance that matters and
  `//! Changes when:` (H1, H2, H5); the `plan/map.md` row names both files; `cargo xtask ci` green.
  `4a16ee8`
  `files: crates/geom/src/contour.rs, crates/geom/src/segment.rs, crates/geom/src/lib.rs`

- `[x]` **S8** the shared test fixtures move into `testkit` — rules: C7, T1, C4.
  Why: `fn millimetres` was written 20 times across 8 crates, `open_path` 5 times and `sample_project`
  twice, although `testkit` exists for exactly this (F7). Test-only: no production line
  change, no ceiling crossed — the finding was duplicated knowledge in 26 test modules.
  Shape: the three helpers have one definition in `model::testing`, behind the non-default `testing`
  feature that `testkit` enables and re-exports them from; `model` itself cannot dev-depend
  on the testkit, because the cycle compiles the library twice and its types stop matching (ADR 0084).
  `crates/model/src/fixtures.rs` keeps the fixtures only the model's own tests need; `param` and `mesh`
  gained the testkit `[dev-dependencies]` entry, `model` reaches the helpers through the feature.
  A shape one crate needs (the 100 × 60 chain, the 600 × 400 one, the parameterised L) stays local and
  is built through `open_path`.
  Done: 20 `millimetres` copies and 4 `open_path` shapes collapse into 3 definitions; the suite is the
  same 1378 tests with no assertion touched (T1, B8); `cargo xtask layers` green.
  `22e0e71`
  `files: crates/model/src/testing.rs, crates/testkit/src/lib.rs`

- `[x]` **S7** the design rules become an ordered refactor plan instead of an analysis: a read-only
  audit re-measures the tree, checks every finding against the code as it stands then, and files one
  small behaviour-preserving subtask per finding (`S8`, `S9`, … in dependency order) in `## Now`, then
  stops. The audit commit touches `plan/` only — no source file and no test. It runs right after S6
  because it is cheap and gives the rest of `## Now` its order; a subtask that edits `main.rs`,
  `crates/ui/src/lib.rs` or `app/src/file_menu.rs` lands before U45, which moves exactly
  those files into `Document` and `tabs.rs`, and U45 then re-plans against the smaller result; a
  subtask inside `geom`, `model`, `scene`, `render` or `param` is independent of U45.
  Findings measured on 2026-11-10, a baseline to re-measure and not a requirement: `F1`
  `app/src/main.rs` 2609 production lines, `impl Z3LApp` ≈1620, `viewport` 637,
  40 fields, 113 functions, ≥8 reasons to change; `F2` `crates/ui/src/lib.rs` `Editor` 18 fields, 60
  public methods, `impl` 1039, four pointer modes plus ribbon state plus eight cards, and three
  document rules inside it (`placement_in_parent`, `NEW_PANEL_LENGTH_MM/WIDTH_MM`,
  `resolve_viewport_pick`); `F3` `crates/model/src/contour_edit.rs` 1572 production lines with 27
  `millimetres_f64`/`radians_f64` conversions and its own projection, split and arc-from-radius
  trigonometry, which L0 `geom` already owns, while the `model/contour.rs` header still claims to be
  the single conversion point; `F4` `Project` ≈90 public methods and `Panel` 63, so one new panel
  field edits `model/panel`, `model/project/panel_cmds`, `engine/panel_cmds` (id, label, params,
  enabled, run), the `COMMANDS` table, `engine/lib.rs`, `ui/panel_card` and often `ui/palette`; `F5`
  file-monoliths with no submodule — `geom/region.rs` 1660 (exact rectangle booleans and general
  contour booleans), `scene/lib.rs` 1277 (camera, ray, grid, light, shadow, frame, picking),
  `render/lib.rs` 1446; `F6` `ui/panel_card.rs` and `ui/object_card.rs` ≈989 each (`impl PanelCard`
  ≈857, `run_action` 74) and `ui/toolbars.rs` 982 (`show_group_row` 146); `F7` shared fixtures
  rewritten in four crates (`millimetres`, `sample_project`, `open_path`) although
  `testkit` exists. Clean at filing time and not a finding: `cargo xtask layers` green, no
  `kernel` or GPU edge in `model`, no `egui` or `model` edge in `render`, the UI dispatches and never
  writes the document, the kernel port is five methods, tests are 39% of the tree.
  Instructions: read `plan/refactor.md` in full before the audit — it holds the measurement recipe
  (§2), the boundary, data, clean-code, documentation and test rules (§3–§7) with ids (`B1`, `D1`,
  `C4`, `H2`, `T1`), the legibility test that defines done (§8), what to borrow from SolidCraft and
  what never to copy (§9), the audit procedure (§10), the subtask template (§11) and the order and
  stopping rules (§12). The goal there is one sentence: a tree a single maintainer can hold in their
  head, where a panel attribute is a three-file change. In short: one module one operation, one
  reason to change stated in the header, geometry below the data and never inside a document type
  (it fixes F3 structurally, the way SolidCraft's `Seg2Geom for Seg2` does), a move never shares a
  commit with a fix, the existing suite passes unchanged, and every new or moved module header names
  its contract, its tolerance, what it refuses and `//! Changes when: …`. Documented debt is not
  re-filed: `plan/debt.md` `[view-state]` already owns selection and open containers in `Editor`, and
  F4's `Project::apply(change)` rewrite touches every command, so it is a question for the owner
  (`plan/questions.md`), not a subtask.
  Re-verify at the start, because the tree will have moved: S6 rewrites the frame tests and the panel
  and inspector documents, so `model/project`, `model/panel` and ADRs 0009, 0026, 0052, 0058, 0082,
  0083 are re-read, not quoted; U45, if it lands first, moves `Session`, `Editor`, `viewport` and
  `FileMenu` into `document.rs`/`tabs.rs`, so F1 and F2 are re-measured on the post-U45 files and the
  audit files no split that U45 already performs; U46, U48, U49, U50 and U52 edit `toolbars.rs`,
  `scene_tree.rs`, `main.rs` and the cards, so a subtask over one of those re-measures it first; R1
  (`plan/rename.md`) renames 13 crates and moves `apps/` to `app/`, so every path here and in
  `plan/map.md` is re-read after it, never copied from this entry.
  Done when `cargo xtask ci` is green on the pre-audit tree, every finding carries a verdict and
  either a subtask id with its `files:` hint or a `plan/debt.md` line under `[design]`, the subtasks
  sit in `## Now` in dependency order, each cites the `plan/refactor.md` rule ids it obeys with the
  production-line number it must reach, `plan/map.md` still describes the tree, and `plan/STATUS.md`
  names the first subtask. Tests: `cargo xtask plan` accepts every new hint and id, and the audit
  commit touches only `plan/`.
  Audit 2026-11-10: re-measured `geom/region.rs` 1660, `model/contour_edit.rs` 1572,
  `render/lib.rs` 1446, `scene/lib.rs` 1277, `ui/lib.rs` 1159, `engine/panel_cmds.rs` 1143,
  `ui/contour_edit.rs` 1112 and `geom/contour.rs` 1046 production lines, `main.rs` 2609; F1–F7
  confirmed except F6 (the two cards at 989 and `toolbars.rs` at 982 are under B4's ceiling, their
  impls under 800) and F4 (one `apply(Change)` per area is an owner decision, filed in
  `plan/questions.md`). Verdicts: F1 -> S21 (Home) and S22 (the chrome), with the `viewport` function
  and the 40-field impl deferred to U45; F2 -> S18 (the three document rules) and S19 (the `Editor`
  split); F3 -> S12 (the maths down to `geom`) and S13 (the split); F5 -> S10, S11 (`region`), S15
  (`scene`), S16, S17 (`render`); F7 -> S8; the three crossings the audit measured beyond the filed
  set -> S9 (`geom/contour`), S14 (`engine/panel_cmds`), S20 (`ui/contour_edit`). `plan/debt.md`
  `[design]` carries the four no-action verdicts. `model/panel/mod.rs` (967) and
  `model/panel/contour.rs` (889) stay under the ceiling and were not filed. `plan/map.md` still
  describes the tree, so no row moved.
  `9deed44`
  `files: plan/refactor.md, plan/BACKLOG.md, crates/model/src/contour_edit.rs, crates/ui/src/lib.rs`

- `[x]` **S6** the frame contract is enforced and written down: the invariants the earlier steps proved
  one by one become one test module, and the documents stop describing the old behaviour. Tests: for
  every creation path (line, polyline, arc, rectangle, circle, polygon, contour, extrusion, primitive,
  panel, group, duplicate) the local zero is the creation anchor and `pivot_local` is zero;
  `vertex_world = translation + rotation * vertex_local` and
  `pivot_world = translation + rotation * pivot_local` for every payload; a geometry edit changes no
  component of `translation`, `rotation` or `pivot_local` (an object edit; a panel outline edit
  re-anchors by X30 and compensates the translation instead); a move changes only `translation`; a turn
  about a pivot keeps `pivot_world`; world-zero keeps vertices, pivot and rotation; duplicate copies
  local fields exactly; undo/redo restores the frame bit for bit; a round trip at the current schema
  keeps every invariant. Docs: ADR 0082 and 0083 (written
  with S5 and X26) are checked against the code, ADRs 0009, 0026, 0052 and 0058 are corrected,
  `PROJECT.md` §"Space and views", `AGENTS.md` §4.10 and the `plan/map.md` rows for the frame, the
  panel and the inspector are updated. Two commits: the invariants with any fix they force, then the
  documents and `cargo xtask ci`.
  `d7ad707`
  `files: crates/model/src/project/mod.rs, docs/decisions, PROJECT.md, plan/map.md, AGENTS.md`
- `[x]` **X30** a panel's frame follows its parameters, its pivot does not: `move_frame_to` shifted the
  pivot by `-min` when a contour edit moved the ring's minimum corner, so the pivot drifted off the
  base corner, and the inspector let every node author a pivot. Expectation: a panel's pivot is
  derived data. An outline edit, a resize, a contour replacement or a rectangle baked into a ring
  creates the bbox, anchors the outline at zero, compensates `translation` so the frame's corner
  keeps its world position and sets `pivot_local = 0`; machining shifts with the outline. A panel's
  pivot is not authored: `set_node_pivot`/`center_node_pivot` return `PanelPivotIsDerived`, both
  committed commands are disabled for a panel, `move_mesh_vertices` never reaches one, and a loaded
  panel with a non-zero pivot is a readable error (ADR 0083). Tests: an outline edit keeps every
  drawn world point and every machining point, `translation` is the new world base corner and the
  pivot is zero; a resize keeps the translation; the contour-create panel reloads after an outline
  edit; the pivot commands refuse a panel and change nothing; the load error.
  `524f58f`
  `files: crates/model/src/panel/mod.rs, crates/model/src/project/panel_cmds.rs, crates/model/src/project/node_cmds.rs, crates/model/src/project/mod.rs`
- `[x]` **X29** a group is anchored at its bounds centre: `group_nodes` builds the container with an
  identity placement while `Container::new` puts the pivot at the centre of the children's bounds, so
  the card shows `Translation (0, 0, 0)` while the pivot sits in the middle of the group — the same
  class of defect as a drawing's frame, and a nested group compounds it. Expectation: grouping
  re-anchors with `rebase_at_anchor(CenterOfBounds)` — the new container's translation is the
  parent-frame centre of the children's union, every child placement moves by `-centre`,
  `pivot_local = 0`, and the children's world transforms do not change. `Container::new` stops
  inventing a pivot (a new container is born at zero), so no caller gets a hidden centre; the
  pre-schema-6 migration keeps `default_container_pivot` and no later pass re-normalizes it. Tests:
  a group of two panels keeps their world bounds and reports the centre as its translation; a group
  inside a rotated container keeps world positions and the parent-frame centre; a group of objects and
  panels uses the same union; no child's rotation changes; one undo entry.
  `1e04142`
  `files: crates/model/src/project/node_cmds.rs, crates/model/src/container.rs, crates/model/src/tree.rs`

- `[x]` **X27** the inspector tells the local and the world truth: the Transform card's X/Y/Z is the
  placement *relative to the parent* and the Pivot card's X/Y/Z is the pivot in the node's own frame,
  so at a nested node nothing on screen says where the node is in the world or what point the gizmo
  turns about, and there is no way to zero a nested node's translation. Expectation: the editable
  fields are labelled `Translation (local to <parent>)`, a read-only `World position` row reads
  `project.world_placement`, the Pivot card adds a read-only `Pivot (world)` from `pivot_world`, and a
  new `node.placement.world_zero` command sets `translation` to zero in the parent frame, keeping the
  rotation (the owner split a rotation reset into its own future command); at the root that is the
  world origin, inside a container the read-only row shows the parent's origin. For a panel the pivot
  fields are read-only: `Local pivot = 0` with the note "base corner" and `Pivot (world) = World
  position`, because the pivot is derived from the geometry, not authored. The card never computes a
  world value itself. Tests: the world rows match `world_placement`/`pivot_world` after a gizmo move
  and a rotation about the pivot; world-zero on a root node and on a node inside a rotated parent
  leaves the world rotation composed exactly as before, leaves vertices and `pivot_local`
  bit-identical and is one undo entry; a panel's pivot fields cannot be edited; the command is in the
  registry and refuses the root.
  `62501ad`
  `files: crates/ui/src/placement_card.rs, crates/ui/src/pivot_card.rs, crates/engine/src/node_cmds.rs`

- `[x]` **X26** a panel is anchored at its base corner: a panel is a parametric entity, not a mesh —
  the core draws a closed contour, extrudes the thickness and then explicitly re-anchors the frame with
  `rebase_at_anchor(BBoxBaseCorner)`, so the local zero *is* the base corner (min-X/min-Y for a
  rectangle, the chosen bbox corner for any other ring), `pivot_local = 0`, and `translation` is the
  parent-frame position of that corner. This is the owner's exception to "a closed body pivots at its
  bounds centre", not to "the local zero is the pivot" (ADR 0083). `add_panel_contour` today subtracts
  the ring's minimum corner when it anchors the outline but never adds it back to the placement, so a
  panel made from a scene contour moves; it is rebased instead, and `panel.contour.create` places the
  panel over its source: the source's world placement converted into the target parent's frame, with
  `params.placement` composed on top as a parent-frame offset (identity means "exactly over the
  source"). Machining, banding and the nominal rectangle keep their panel-local frame. Tests: a new
  rectangle panel is at the parent origin with a zero pivot; a ring panel's world vertices equal the
  source contour's and its pivot sits at the bbox base corner; a ring whose bounds do not start at zero
  is anchored without moving a world point; a nested parent and a rotated panel placement both keep the
  world corner equal to `world_placement ∘ (0, 0, 0)`; one undo entry.
  `c992043`
  `files: crates/model/src/panel/mod.rs, crates/model/src/project/panel_cmds.rs, crates/engine/src/panel_cmds/panel.rs`

- `[x]` **X25** a primitive lands under the pointer in a nested container: `place_primitive` handed
  `WorkPlane::placement_at` — a world placement — to `object.primitive.create` as a placement relative
  to the parent, so an armed container that was moved or turned put the cube somewhere else.
  Expectation: the editor converts the placement with the parent's inverse exactly as X24 does, and
  `object.primitive.create` keeps its mesh centred with a zero pivot, so the primitive's translation is
  the parent-frame position of the clicked point. Tests: the same click at the root and inside a
  rotated, moved container puts the primitive on the pointer; its pivot is zero, its mesh bounds are
  symmetric about the local zero, and the document changes once.
  `5370454`
  `files: crates/ui/src/lib.rs, app/src/gizmo_math.rs, crates/engine/src/object_cmds.rs`

- `[x]` **X24** a drawing is born at its own zero: a line drawn at (600, 400) stores
  `translation = (0, 0, 0)` and puts (600, 400) into `pivot_local`, so the card honestly reports a
  translation of zero and the node cannot be moved to the world origin by its translation; a drawing
  made inside a moved or rotated container lands somewhere else, because the editor passes the work
  plane's *world* placement where the command expects a placement *relative to the parent*.
  Expectation: `object.path.create` and `object.extrude.create` rebase the figure with
  `rebase_at_anchor(CreationPivot)` and store `Pivot::ZERO`, so an open line's local zero is its first
  point, a closed ring's is its bounds centre, and every world point stays on the clicked point; the
  editor converts the one world placement the shell hands it into the target parent's frame with
  `Placement::inverse(parent_world)` in `commit_drawing`. `object.path.extrude` turns a node into a
  body in place and leaves its frame alone. The command docs that call the path "local" and the
  `add_object_with_pivot` doc are corrected here; the ADRs that describe the old behaviour are
  rewritten in S6. Tests: a line at (600, 400) has its first point in `translation`, zero in
  `pivot_local` and vertices around zero; a closed rectangle has its bounds centre in `translation`; a
  figure drawn into a rotated, moved container has `world_placement ∘ vertices_local` on the clicked
  points and a parent-frame `translation`; extrusion keeps the frame of the path it grew from; each
  creation is one undo entry.
  `617a973`
  `files: crates/engine/src/object_cmds.rs, crates/model/src/project/object_cmds.rs, crates/ui/src/lib.rs`

- `[x]` **S5** one operation chooses a node's frame: a new `crates/model/src/frame.rs` holds
  `rebase_at_anchor(strategy)` and the three strategies the owner approved — `CreationPivot` (an open
  chain's first point, a closed ring's bounds centre), `BBoxBaseCorner` (the local min-X/min-Y corner,
  or a named corner on request) and `CenterOfBounds` (the centre of a group's children). One rule with
  a small adapter per content kind (a `Path`, a `Contour`, a container's children): move the content by
  `-anchor`, keep the rotation, set the translation to where the anchor was, and leave the pivot at
  zero. `Path::translated([Length; 2])` mirrors `Contour::translated` — both ends of a line move, an
  arc moves by its centre, ids and angles stay — and `Placement::inverse` inverts a rigid frame (the
  conjugate quaternion and `-R⁻¹t`), so `inverse(parent) ∘ world` is the parent-frame placement of a
  world frame; it is the missing half of the existing `Placement::compose`.
  No command calls the new code in this step, so nothing visible moves. Tests: an open chain anchored
  at its first point and a closed ring at its bounds centre keep every world point within a
  micrometre; a rebased contour keeps its segment ids, centres and angles; `inverse` round-trips
  through `compose` and maps a world point back to its local one under a rotated parent;
  `BBoxBaseCorner` answers min-X/min-Y by default and a named corner on request; `CenterOfBounds` of
  mixed panels and objects is the centre of their union. ADR 0082 records the strategies and the rule
  that a frame is chosen only at creation.
  `d6a09a5`
  `files: crates/model/src, crates/model/src/placement.rs, crates/model/src/contour.rs`

- `[x]` **X23** the ribbon's *Close* leaves the ring a draft: a polyline closed from the floating
  tool strip becomes a ring on screen but is never committed, so the closed chain stays a draft with
  the last rubber band still pointing at the strip and the document never learns about the figure
  (observed 2026-11-10; the status bar's *Close* and a click on the first point do commit).
  Expectation: closing is one operation — close, then commit — whichever entry point asked for it
  (ADR 0052: "*Close* closes and commits in one step"). Suspected cause: `Editor::close_drawing` is a
  public primitive that only closes; the pair is written out by hand in the status bar, inferred from
  `is_finished` for a click in the viewport, and forgotten by `ToolAction::CloseDrawing`, while the
  gizmo keeps its cached preview because a closed draft's `preview` answers `Ok(None)`. Fix: one
  shell method `close_draft` owns close+commit, the ribbon and the status bar call it, the gizmo
  reports a close instead of performing it, and `Editor::close_and_commit_drawing` reopens the ring
  when the commit refuses it. The floating strip also leaves a band of itself hoverable, so the rubber
  band can follow the pointer onto the toolbar: the strip blocks the pointer over its whole
  rectangle. Tests: the ribbon reports the close and writes nothing; `close_and_commit_drawing`
  closes and commits as one undo entry and a refused close changes nothing; a closed draft drops the
  cached preview; a pointer over the strip band does not hover the viewport behind it. ADR 0052
  already decides the behaviour, so this adds no record.
  `ed0e8af`
  `files: app/src/main.rs, app/src/draw_gizmo.rs, crates/ui/src/lib.rs, crates/ui/src/toolbars.rs`

- `[x]` **U51** the toolbars float over the design space: the ribbon is an `Order::Middle` overlay
  anchored to the window below the header instead of a top panel, so the scene image runs under it,
  a translucent ribbon blends with the furniture, and resizing a side panel never reflows or jumps
  the strip. The side panels are inset by the reserved band; the orientation widget and *Frame all*
  use the uncovered part of the view, the fit distance scaled by the covered share and the target
  panned half the covered height. The reserved height is deterministic from the open state
  (`toolbars::height`) and the measured rectangle takes over once egui has sized the area. Tests: the
  strip keeps its anchor and width across side-panel resizes and covers the rendered rect; a click on
  it never reaches the viewport; the drawn band equals the reserved one; frame-all keeps the bounds
  inside the uncovered view. ADR 0080.
  `f5270e2`
  `files: app/src/main.rs, crates/ui/src/toolbars.rs, crates/ui/src/theme.rs`

- `[x]` **U63** the display style belongs to one view: `Leaf` carries `ShadingStyle`, the cluster's
  five style buttons read and write the active leaf's style, and `ViewCluster` stops owning a
  global style. `ViewportRenderer::render_views` takes a `ViewSpec { camera, region, shading }` per
  view and builds `StylePasses` inside the pass loop, so *Edges*, *Shaded*, *Wire*, *Hidden* and
  *Ghost* differ between neighbours while one texture and one edge buffer still serve the
  workspace. The diagnostic `all_edges` switch stays global. `SceneFrame::shading` remains the
  single-view fallback and follows the active leaf. Tests: two views keep different styles through
  a frame build and a style change reaches only the active leaf; the renderer's per-view pass
  mapping matches `StylePasses`; opening a scene keeps each layout's styles; the settings default
  applies to a new view and to the active one when changed.
  `009a73f`
  `files: crates/render/src/lib.rs, app/src/view_layout.rs, app/src/view_cluster.rs, app/src/main.rs`

- `[x]` **U62** the active view expands over the whole workspace and comes back: `Layout` gains
  `maximized: Option<LeafId>`; `regions()` returns one full-area rectangle for that leaf and
  `dividers()` is empty, so borders and picking see one surface. `toggle_maximized()` expands the
  active view and restores the tree unchanged — every ratio and camera stays where the user left
  it — and `set_kind` clears the mode. The cluster gains a pressed *Expand* / *Restore* button
  (`view/maximize`, `view/restore` drawn assets), `ClusterAction::ToggleMaximize` and the `Alt+W`
  shortcut; the settings shortcut table names it. A single-view layout disables the button and the
  key does nothing. Tests: expand returns one region on the whole area and no borders; restore
  returns the same four rectangles, ratios and cameras; a layout switch leaves the mode; `Alt+W`
  is consumed and the single layout refuses it; the icon files pass the existing footprint and
  coverage tests and the URI count is 74.
  `2cbc453`
  `files: app/src/view_layout.rs, app/src/view_cluster.rs, app/src/main.rs, crates/ui/src/settings.rs, assets/icons/view, crates/ui/src/icons.rs`

- `[x]` **U61** *Frame all* fits the objects the scene has now: the app stores `scene_bounds` from
  the latest `evaluate`, and `frame_all` computes `scene_build::home_camera(scene_bounds)` on every
  press, then frames only the active view. `Leaf::frame` keeps the view's projection kind: a
  perspective view stays perspective and an orthographic view stays orthographic with the fit
  height, while the direction and roll follow the existing rule. The one-shot `home_camera` field
  and `opening_camera` helper go away; `Layout::new`/`reset_cameras` take the fit camera and the
  opening view, so a standard `Single` view is still the opening preset. Tests: a larger scene
  gives a larger fit distance; a custom orthographic view stays orthographic and fits; a standard
  view keeps its direction and ortho; an empty scene still yields a usable camera. A standard view
  the user made perspective also keeps that projection.
  `33c2275`
  `files: app/src/main.rs, app/src/view_layout.rs, app/src/scene_build.rs`

- `[x]` **U60** every layout remembers its own views: `Layout` holds one `LayoutState` per
  `LayoutKind` (tree, leaves, active, next id) instead of one tree that `set_kind` reshapes. First
  use of a layout builds its standard state: `Quad` = top-left `Front`, bottom-left `Top`,
  top-right `Left`, bottom-right `Axonometric`; `TwoColumns` = left `Front`, right `Axonometric`;
  `TwoRows` = top `Front`, bottom `Axonometric`; `Single` = the settings opening view. Switching
  away and back restores the cameras, presets, active view and every split ratio the user left;
  opening a file refits every stored layout with `reset_cameras(home, opening_view)` while keeping
  each layout's standard presets. The active view is the only target: `main.rs` drops
  `pointer_leaf`/`target_leaf = hovered`; orbit, pan, zoom, `O`, `Home`, presets, selection, gizmos
  and the cluster act on `layout.active()`, a press of any button over a view activates it, a
  border press still resizes without changing it, and the wheel only zooms when the pointer is over
  the active view. Tests: the three split layouts carry their standard views and ortho; a layout
  round-trip restores camera, preset, ratio and active; opening a scene refits every layout; a
  gesture over an inactive view is ignored until a press activates it; a border drag keeps the
  active view. ADR 0079 records the layout state.
  `c014bf9`
  `files: app/src/view_layout.rs, app/src/main.rs`

- `[x]` **U59** the standard views become the six the owner names: `OpeningView` gains `Left` and
  `Bottom` and takes the owner's eye convention — `Front` looks from `+Y` to `-Y`, `Left` from `+X`
  to `-X`, `Top` from `+Z` down, `Bottom` from `-Z` up, `Right` from `-X` to `+X` — while
  `Axonometric` stays the three-quarter default. `ALL`, `label()` and `direction()` carry all six;
  `is_standard()` names the five non-axonometric views. Applying a standard preset sets the camera
  orthographic without moving its target, distance or visible height (`Camera::set_orthographic`
  converts a perspective view by the same height rule as the toggle); the corner widget's axis balls
  do the same through `Leaf::look_from`, so a click on a world axis is an orthographic view. Standard
  views are defaults, not modes: `O` still toggles projection in every view and leaves the preset
  name alone. Tests: every direction and label; `ALL` has six; a standard preset and an axis snap
  are orthographic; an axonometric preset and a free direction keep the projection; the toggle works
  in a standard view and the preset stays; `set_orthographic` preserves the visible height.
  `7dc71d1`
  `files: crates/ui/src/display.rs, crates/scene/src/lib.rs, app/src/view_layout.rs`

- `[x]` **U58** the corner widget gains the roll ring and its step setting: a functional ring on a
  52 pt radius in a 124 pt square rotates the camera about its view axis, always visible with the
  widget, with four fixed nodes at the top, left, bottom and right carrying 0°, 90°, 180° and 270°
  and an accent handle at the camera's roll. A node click sets the absolute roll (0° resets); a drag
  anywhere on the annulus turns the camera with the pointer, quantised to the step from the workspace
  settings. The drag accumulates the unwrapped visual angle and applies the difference from what was
  already applied, so a slow drag never loses a step and the ±180° seam does not jump; the axis balls
  keep their hit squares and win an overlapping hit, and a press on a node never starts a hand turn.
  `Gizmo` owns the drag state; `GizmoAction` gains `RollTo(Degrees)` and `RollBy(Degrees)`. The shell
  passes the step and keeps the ring's drag out of the armed navigation and middle-button orbit.
  `ViewportSettings.roll_step_degrees: u32` defaults to 1, clamps to `1..=15` and is drawn in the
  Viewport section as a `DragValue`; the settings JSON needs no version bump because the container
  already has `#[serde(default)]`. Tests: node positions and degrees; a 37° drag at step 1 gives 37°
  and at step 5 gives 35°; a sub-step drag does nothing; the remainder carries; the seam does not
  jump; a node click wins over a drag; the ring hit excludes the balls; the handle follows the roll;
  orbit keeps the roll and a preset resets it; a ring drag is reported to the shell so it cannot
  orbit the viewport; the setting clamps and applies live.
  `8c329ad`
  `files: app/src/gizmo.rs, crates/ui/src/settings.rs, app/src/main.rs`

- `[x]` **U57** the camera rolls about its own view axis: `Camera` has no roll, so `right()` is
  horizontal, `up()` follows yaw and pitch only, and the readout's roll is always zero. Add a
  `roll: f64` (radians, view state like yaw and pitch, never document data): rotate the analytic base
  `right`/`up` about `forward` by the roll, keeping `up = right × forward`; a positive roll turns the
  image counter-clockwise. `roll()`, `roll_to(f64)` and `roll_by(f64)` normalise into `0..TAU`,
  ignore non-finite input and refuse a pinned `FixedBasis`, like `orbit`. `look_from` and
  `look_from_oriented` reset the roll; `orbit`, `pan_pixels`, `zoom`, `toggle_projection` and
  `with_projection` keep it. Presets, Home, Frame all and axis balls reset through
  `look_from_oriented`, orbit keeps. The readout takes `signed_degrees(camera.roll())`; ADR 0078
  records why the field is on the camera rather than a post-multiplied matrix, and ADR 0057 notes
  that a pole's canonical up is the zero-roll case. `Leaf::roll_to`/`roll_by` land with U58 because
  they would be dead code until the ring can call them.
  Tests: +90° sends `right` into `up` and the image of a world point from right to up; the view
  matrix stays orthonormal; picking and panning follow the rolled basis; a pole rolls without moving
  forward, eye or target; snaps reset while orbit keeps; a pinned camera ignores the roll; the
  readout shows the field.
  `6cd7ee6`
  `files: crates/scene/src/lib.rs, app/src/view_layout.rs, app/src/gizmo.rs`

- `[x]` **U56** the projection toggle joins the corner widget as a flat icon: the corner orientation
  widget has no projection control, and its Home button is the only control under the cube, drawn as
  a filled plate. Add a 20 pt projection icon in a 22 pt cell directly under the cube, centred, with
  no filled cell at rest — only the glyph — and a faint rounded wash on hover or press; a placeholder
  asset falls back to a frameless text button. It is absent with the widget while an authored camera
  is active. `GizmoAction::ToggleProjection` joins `LookFrom` and `Home`; the shell factors the two
  existing projection arms into one `toggle_view_projection(leaf)` helper, so the ribbon, the
  Display popover and the new button cannot disagree. The readout moves one row down and
  `widget_rect` grows by the button row; the stale "Home is under the cube" comments are fixed.
  Tests: the projection rect is inside the widget and below the cube; a click returns
  `ToggleProjection`; the icon and hint follow the projection; a flat button paints no filled rect
  at rest and one on hover; an undrawn placeholder draws its label.
  `879f456`
  `files: app/src/gizmo.rs, crates/ui/src/icons.rs, app/src/main.rs`

- `[x]` **X20** a pole view has a canonical up: clicking the top view inherited whatever yaw the
  camera had, so the elevation arrived rolled. `Camera::look_from_oriented(direction, up)` takes the
  roll from a world up when the direction is a pole and keeps the existing yaw rule otherwise, and
  `canonical_up` is `+Y` for the top and bottom views and `+Z` for the rest. The widget's
  `GizmoAction::LookFrom`, `Leaf::apply_preset`, `Leaf::look_from`, `Leaf::frame` and
  `opening_camera` use it, so a top view looks down with `+Y` up and `+X` right, a bottom view looks
  up with `+Y` up and `-X` right, and the side and front views keep `+Z` up; the target, the distance
  and the projection do not move. ADR 0057 records the snap. Tests: an arbitrary yaw still lands on
  the canonical basis at both poles; a side view ignores the requested up; a pole with an up
  parallel to the view keeps its yaw; a preset and the widget produce the same camera.
  `b6a974f`
  `files: crates/scene/src/lib.rs, app/src/view_layout.rs`

- `[x]` **X19** the extrusion pulls a phantom body: the arrow detached from the body while the pull
  was open and the body only appeared after release. The pull now draws a wireframe prism at the
  preview height — the sampled contour at the base and at the preview, joined by a vertical edge at
  every sampled corner — and the arrow sits on its top face, so the preview moves with the pointer
  while the document keeps the last committed height. `Body` keeps the contour's sampled points,
  `ghost_edges` builds the prism, `paint` draws it before the arrow in a translucent accent, and
  Escape drops the pull without touching the body. Tests: the ghost top is at the preview height
  and the base at zero; a drag changes the ghost with no revision or undo entry; release writes one
  height command and one undo restores it; Escape keeps the committed height. A solid preview is
  recorded in `plan/debt.md`.
  `efb153c`
  `files: app/src/extrude_gizmo.rs`

- `[x]` **X18** a figure's geometry is editable in its card: the object card had no radius for a
  circle, no width and height for a rectangle and no side count for a polygon, and a constructive
  body's drawn path was not in the summary at all. The card now shows the fields the figure has —
  circle radius, rectangle width and height, polygon sides (`3..=128`) and radius, a single arc's
  radius and end angle — for a `Path` node and for the constructive body that owns a path, and Apply
  writes one command with one undo entry. `Constructive::path()` already existed; the summary now
  carries it, and a *Figure* section reads the fields through
  `circle_frame`/`rectangle_frame`/`polygon_frame`/`arc_frame` and writes them through the existing
  model setters. The edit dispatches `object.contour.replace` for a body and `object.path.replace`
  for a path node, both of which store the `Path` itself, so the shape tag and the segment ids
  survive; the fields are disabled while the viewport owns the working copy. Tests: each field
  reshapes the path and keeps its tag; a constructive body keeps its tag; a card edit during a
  viewport edit is refused; one undo restores the figure.
  `073fdb6`
  `files: crates/ui/src/object_card.rs, crates/model/src/object.rs, crates/engine/src/object_cmds.rs`

- `[x]` **X17** along-contour movement has a length, a stop and a collapse: the mode shows no length
  field, the node can pass the opposite node, and a zero-length segment cannot be finished.
  Expectation: a length field shows the distance from the segment's opposite end and accepts a
  typed length; the node cannot pass the opposite node; at 0 the corner reaches it, and Apply
  removes the zero-length segment and joins the two nodes; a ring keeps at least three segments.
  Suspected cause: `numeric_entry` opens only when `grip_number` returns a number, and an untagged
  polyline corner has none, while an arc corner numbers an angle or a radius; nothing clamps at the
  opposite node and nothing records a collapse. Fix: build the entry from the drag motion (`Length`,
  label `L`, value from the other end, Enter moves the corner that far along the support, arc length
  for an arc); clamp to `0..=segment_length`, record `collapse` on `ContourEdit`, remove collapsed
  segments in `apply`, refuse a ring below three, and keep one undo entry. Tests: a typed length
  moves the corner; a drag cannot pass the opposite node; reaching 0 collapses and Apply joins the
  nodes; a ring of three refuses; the undo entry is one.
  `fc2d1f3`
  `files: app/src/contour_gizmo.rs, crates/model/src/contour_edit.rs, crates/ui/src/contour_edit.rs`

- `[x]` **X16** a rectangle and a polygon keep their figure: dragging a side midpoint collapses a
  rectangle to a line, a rotated rectangle turns into a parallelogram and a corner drag then yields
  a width of thousands of millimetres. Expectation: a midpoint drag changes one extent and never
  makes it zero, a rectangle keeps right angles and its axes at any angle, a corner drag stays in
  the document range, and a figure edited along a side stops being that figure and becomes a plain
  polyline. Owner decision: a midpoint crossing the opposite side clamps at a minimum extent of
  1 mm instead of mirroring. Suspected cause: `move_rectangle_midpoint` refuses a non-positive half
  but leaves a sliver; `rectangle_frame` never orthogonalises the axes and
  `PathShape::fits(Rectangle)` only counts four lines; `move_rectangle_corner` does not clamp;
  `rebuild` keeps the tag through an along-contour edit. Fix: orthonormalise the axes and require
  right angles within a micrometre, clamp the midpoint at the minimum, clamp the corner, and drop
  the tag on a topology change. Tests: a rotated rectangle keeps right angles through a midpoint
  drag; a midpoint drag never yields zero; a corner drag cannot leave the range; an along-contour
  edit drops the tag; a tagged rectangle that is not right-angled is a load error.
  `bf07643`
  `files: crates/model/src/contour_edit.rs, crates/model/src/contour.rs, crates/ui/src/contour_grips.rs`

- `[x]` **X14** the grip set matches the figure: a regular polygon shows a phantom node outside its
  first side whose drag cannot be finished, and dragging a circle's rim deforms one quarter until
  the path is invalid. Expectation: a polygon shows its vertices and centre only and takes its
  radius from a vertex and from the card; a circle can be pulled from any point on its rim in any
  mode and only its radius changes; no grip sits off the figure. Suspected cause:
  `PolygonFrame::radius_point` sits on the circumcircle midway between the first two vertices,
  outside the first side; a tagged circle is four quarter arcs, and `grip_at` offers the synthetic
  `ArcRadius` on any hovered arc, which deforms one quarter. Fix: drop
  `ContourGrip::PolygonRadius` from the grip list and its number/value/label/drag/set tables; add a
  circle-rim grip for a `PathShape::Circle` draft that calls `set_circle_radius_at` and numbers `R`;
  an untagged arc chain keeps `ArcPoint`/`ArcRadius`. Tests: a circle pulled at 37° stays round and
  takes the radius from the centre; a polygon has no grip off the figure; a vertex still scales it;
  an arc chain keeps its arc grips.
  `916b15e`
  `files: crates/ui/src/contour_grips.rs, crates/model/src/contour_edit.rs, app/src/contour_gizmo.rs`

- `[x]` **X15** the pointer grabs the node it is on: a press that visually lands on a grip often does
  not grab it, and the cursor turns into a hand over a node. Expectation: a press within the grip's
  hit radius grabs it even when the pointer moves a few points before egui's drag threshold, and
  the cursor stays the default arrow. Suspected cause: `ContourGizmo::update` resolves the grip from
  the current pointer when `drag_started` fires, which is after the threshold, and `cursor()`
  returns `Grab`/`Grabbing`/`PointingHand`. Fix: resolve from `pointer.press_origin()`, keep the
  grabbed grip for the whole drag, keep the 9–12 pt hit radius and let the enlarged hovered grip
  carry the feedback; `cursor()` returns `Default` and the shell's contour branch goes. Tests: a
  press exactly on a grip grabs it; a press 12 pt away does not; a press followed by a 5 pt move
  before the threshold still grabs; the cursor is the default.
  `52f1d0f`
  `files: app/src/contour_gizmo.rs, app/src/main.rs`

- `[x]` **X13** an arc follows its nodes: an arc cannot be reshaped by dragging its nodes — the
  endpoints only slide along the arc and change its angle — and dragging the middle node makes the
  radius jump to an absurd value. Expectation: every node follows the pointer; a free endpoint
  rebuilds the adjoining arc through its other end and its current mid point, the mid node rebuilds
  it through both endpoints and the new mid point, the centre still moves the whole arc, and
  sliding along the arc stays an explicit mode. Suspected cause: `ContourGizmo::dragged_point`
  projects every free corner onto an adjoining arc's circle, and the `ArcPoint`/`ArcRadius` drags
  call `Path::set_arc_radius_at`, which takes the radius from the pointer's distance to the centre.
  Fix: project only for `CornerMove::Along`; rebuild in `Path::free_corner` and a new
  `set_arc_through_midpoint`; refuse a degenerate rebuild, keep the last valid arc and cap the
  radius at the document range. Tests: a free arc end follows the pointer and changes the radius;
  the other end stays; the mid node stays finite; a collinear mid point is refused; the along mode
  keeps centre and radius. ADR 0075 is updated.
  `64c11d3`
  `files: crates/model/src/contour_edit.rs, app/src/contour_gizmo.rs`

- `[x]` **X12** a drawing tool can be switched and cancelled: choosing another drawing tool while one
  runs does nothing, Escape does not reset the tool, and only Ctrl+Esc discards. Expectation:
  choosing another tool ends the running one and starts the new one, Escape cancels the draft and
  leaves the tool with nothing written, Enter and the right button commit a valid draft, the
  drawing shortcuts work while a draft runs, and the status line names the keys. Owner decision: a
  tool switch discards the running draft, because nothing was written and undo gains no half
  figure. Suspected cause: `Editor::start_drawing_with` refuses while `drawing.is_some()`, the shell
  skips the shortcut table while a draft runs, and Escape and Enter both commit (U53/ADR 0076).
  Fix: replace the draft instead of refusing, route Escape to `cancel_drawing`, keep Enter and the
  right button on commit, and let a failed commit keep the draft and the tool. Tests: start a
  polyline, press R, the rectangle tool is live with an empty draft; Escape leaves the tool and the
  document untouched; Enter commits; a shortcut starts a tool while a draft runs; a failed commit
  keeps it. ADR 0076 is updated.
  `62cfc45`
  `files: crates/ui/src/lib.rs, app/src/main.rs, app/src/draw_gizmo.rs`

- `[x]` **X21** a polyline closes through the arc it is drawing: with arc mode on and the arc's start
  and middle already placed, the *Close* button refused with "the arc is still waiting for its end
  point", so the ring could not be finished by that arc, and the first node was not highlighted as
  the closing joint while the arc waited. Expectation: *Close* completes the pending arc from the
  chain's stored end through its middle point to the first start and closes the ring, both close
  buttons enable from two segments on — the count a closing segment already needs — and the first
  node turns green when a click there would close the chain, in arc mode too. Suspected cause:
  `DrawDraft::close` refused while `pending_arc.is_some()`, `DrawDraft::can_close` demanded
  `pending_arc.is_none()` so the green first-point highlight and the ribbon's *Close* were off, and
  `draft_can_close` plus the status bar demanded three segments. Fix: `closing_segment` builds the
  pending arc as the closing segment through the first start and `close`/`to_path` share it,
  `can_close` counts the pending arc, both close buttons enable from two segments through
  `draft_can_close`, and `closes_at` lights the first node. Undo reopens a closed chain before it
  takes the waiting arc; `push` refuses a closed draft first. Tests: a two-line chain with a pending
  arc closes and reaches a contour; its closing segment is the arc; a degenerate closing arc is
  refused and leaves the draft editable; undo keeps the closing arc; the first node lights up with a
  pending arc; both Close buttons enable from two segments; the gesture commits one closed path and
  one undo entry. ADR 0077.
  `8ff248f`
  `files: crates/ui/src/contour_edit.rs, app/src/draw_gizmo.rs, crates/ui/src/toolbars.rs, app/src/main.rs`

- `[x]` **X11** a polyline closed by an arc is one ring: a chain whose last segment is an arc never
  closes — the third click on the first point does not finish it and the command reports "path
  segment 2 does not meet the next segment" — and the arc preview blinks at an intermediate click.
  Expectation: an arc's derived endpoints join their neighbours within the drawing tolerance, a
  closing click in arc mode ends the arc on the first point and closes the ring, and the preview
  keeps the pending arc and never blanks. Suspected cause: the joint tolerance is a constant
  micrometre (ADR 0072), while an arc endpoint is derived from a rounded centre, radius and angle
  and misses by `radius × 8.73e-6` — about 5 µm on a 600 mm arc; `DrawDraft::finish_arc` sets
  `closed` without validating the ring, and `preview` clears the cache when it returns `Ok(None)`.
  Fix: a pair rule, `1 µm + arc_slack(first) + arc_slack(next)` with `arc_slack = radius × 8.73e-6`
  (zero for a line), used by `Path::assemble`, `Contour::assemble` and `to_geometry`; `finish_arc`
  closes through `close()`; `preview` keeps the last valid path and paints the pending arc.
  Tests: a 600 mm arc closes a polyline and reaches a contour; the same ring extrudes; a 20 µm gap
  on a 100 mm arc is still refused; a rejected preview keeps the last valid one; a 1 µm gap loads.
  Correct ADR 0072; note explicit arc endpoints (schema 20) in `plan/debt.md`.
  `f3123d7`
  `files: crates/model/src/contour.rs, crates/ui/src/contour_edit.rs, app/src/draw_gizmo.rs`

- `[x]` **U55** a fresh extrusion pulls its height in the viewport: the ribbon creates the body at
  the last height used in the session (100 mm at first) and reports it, so an arrow runs from the
  contour's bounds centre along the body's local `+Z`. Dragging it writes one
  `object.extrude.height.set` on release and keeps the pull open; a bare click or Enter finishes,
  Escape drops the pull at the height the document already holds, and a typed number applies the
  same way. The height is session view state until the command, never a document default. Tests: a
  drag maps to millimetres along the body's own axis, a click finishes at the pull's height, a
  pulled height becomes the next extrusion's default, and a path has no pull.
  `5efa195`
  `files: app/src/main.rs`

- `[x]` **U54** every figure exposes its grips: a circle its centre and four quadrants, an arc its
  centre, a midpoint and a radius grip on a hovered curve, a rectangle its corners, four side
  midpoints and centre, a regular polygon its vertices, centre and radius point. A number field
  follows a grip drag and names its own dimension — a radius for a circle, arc or polygon, an angle
  for an arc end, `W` or `H` for a rectangle side; Enter applies it without leaving the edit and Esc
  restores the drag-start value. Free movement is the default, an HUD toggle switches to the segment
  the pointer picked at the drag start, and a tagged figure keeps its constraint through every drag.
  The polygon side count stays in the object card. Tests: a quadrant drag keeps the circle round; an
  arc centre moves the arc; a rectangle midpoint changes one extent; a polygon vertex keeps every
  side; a numeric entry parses its kind and applies it.
  ADR 0075 — `1321fee`
  `files: app/src/contour_gizmo.rs`

- `[x]` **U53** the drawing tools that finish a shape: `DrawTool` gains arc from centre (three
  clicks), circle through three points, rectangle from its centre (two clicks), a directed
  rectangle as its own button (centre → side direction → corner, `Shift+D`) and a regular polygon
  (centre plus a rim point, `N` from the ribbon, `3..=128` sides). Tab switches polyline input
  between a straight segment and an arc and Alt ignores the end and grid snaps; the closing segment
  of a polyline is an arc when the closing click is taken in arc mode, and it always starts at the
  stored end. A preview that cannot become a path keeps the last valid preview and the raw chain
  stays drawn, so a drawing never blinks out at an intermediate click; the status line names the
  reason instead. Escape or the right button commits, Ctrl+Esc or Cancel discards, and a committed
  figure opens its own edit mode. Tests: Tab builds a straight then an arc segment; an arc closes
  the chain; a degenerate arc step is refused; each new tool builds and commits its path; an
  invalid intermediate preview keeps the previous one; a committed shape is in edit mode.
  ADR 0076 — `9778d35`
  `files: crates/ui/src/contour_edit.rs`

- `[x]` **A11** an extrusion owns the path it grew from: `Constructive` stores `{ path, features }`
  and `Extrude` keeps only its height, so the contour is no longer copied and "absorbed" means the
  body holds the one path. `object.path.extrude` turns the selected `Path` node into a constructive
  body in place (no sibling, no orphan), `object.contour.replace` edits the path inside the body and
  the mesh cache keys on it, and `object.extrude.height.set` drives the pull. Schema 19 migrates a
  version 18 `extrude.contour` into `constructive.path`. Tests: extruding a path replaces the node
  and leaves no second object; editing the contour inside the body rebuilds its mesh; the height
  command keeps the path; an old file loads into the new shape and saves without a contour copy.
  ADR 0074 — `c98f590`
  `files: crates/model/src/object.rs`

- `[x]` **A10** a corner moves freely or along the segment picked at drag start: `move_corner_at`
  takes a `CornerMove` (`Free` or `AlongContour`) plus the target resolved once by the caller from
  the initial drag vector, so a junction does not change its mind mid-drag. A free arc endpoint takes
  the point and rebuilds the arc through the other end and its current mid-arc point, so the radius
  follows the drag and the arc can be shortened; a degenerate step is refused and the grip stays on
  the last valid arc. Numeric grip values land in the document layer: arc radius and end angle,
  circle radius, rectangle width and height, polygon radius. Tests: a free arc end changes the
  radius; the arc can be shortened to its chord; a degenerate target is refused; the along-contour
  target is the segment chosen at the start; each numeric value keeps the figure's own constraint.
  `9553175`
  `files: crates/model/src/contour_edit.rs`

- `[x]` **A9** a path remembers the shape it was drawn as: `Path` gains an optional `PathShape`
  (`Rectangle`, `Circle`, `RegularPolygon`) at schema 19, an edit-intent tag rather than stored
  dimensions — the centre, radius and side count are derived from the segments, the tag only says
  which constraint set the grips apply. Structural constructors land with it: arc from centre
  (centre, start, end), circle through three points, rectangle from its centre, rectangle from
  centre plus a side direction, and a regular polygon from centre, rim point and `3..=128` sides.
  A topology change (split, join, dropped segment) clears the tag; a tag that contradicts the
  geometry is a readable load error, not a silent reinterpretation. Tests: each constructor sets its
  tag and its geometry; a rectangle edited by a corner keeps the tag; a split clears it; a version 18
  file loads without a tag; an unknown tag is an error.
  ADR 0073 — `9d7476f`
  `files: crates/model/src/contour.rs`

- `[x]` **A8** one joint tolerance for a ring: `Contour::assemble` compares a joint with the same
  one-micrometre bound `Path` already uses instead of demanding exact equality. An arc stores its
  centre, radius and angles, so its endpoints are derived and can miss the drawn point by a
  micrometre after rounding, while `Path` accepted the joint and `Contour` refused it: a polyline
  closed with an arc failed with "path segment 2 does not meet the next segment", the arc-arc joint
  recorded in `plan/debt.md` failed the same way, and `DrawingDraft::closing_segment` could only add
  a straight line. One rule, stated in ADR 0072, covers the path, the ring and `to_geometry`.
  Tests: a ring whose arc endpoint misses the next start by one micrometre loads and converts to
  geometry; two micrometres still fail; an arc that closes a polyline builds.
  ADR 0072 — `a00cb6f`
  `files: crates/model/src/contour.rs`

- `[x]` **U44** a ground shadow: every object that rests on the floor casts a soft contact shadow, so
  a cabinet reads as standing on something instead of floating in a grid. `ContactShadow` is frame
  data in `crates/scene` beside `Grid`: a node `Id`, a centre on the ground plane and two half-axes
  derived from the object's world bounds, covering 92 % of its footprint so the ellipse stays inside
  the outline. One shadow per root node whose solid subtree touches the floor, with a 0.5 mm
  tolerance; a path or drawing on the work plane casts nothing. The renderer draws one unlit
  transparent triangle fan per shadow with a radial falloff in the shader — no shadow map, no extra
  pass, no texture — on a plane just below the grid, and the switch and strength travel in the camera
  uniform, so toggling uploads nothing. A checkbox and the strength slider sit in the display-settings
  popover. Tests: a bound with no floor contact draws nothing; the ellipse stays inside the footprint;
  the switch empties the pass; the sample scene emits exactly one shadow. ADR 0071 — `4e0348f`
  `files: crates/scene/src/lib.rs, crates/render/src/lib.rs`

- `[x]` **X10** every triangle edge is drawn, and far edges show through near panels: a flat panel
  draws the diagonals of its triangulation instead of its outline, and a panel a metre behind another
  shows its edges through it in *shaded with edges* and *wireframe*. A dark viewport draws dark ink,
  so edges vanish on the default background. Expectation: the default edge pass draws form edges only
  — a boundary or a real crease, so a box shows twelve, not eighteen, and a triangular body nine —
  the full triangulation is a switch in the display settings, the ink is light on a dark viewport,
  and an edge behind a face is not drawn unless the *hidden edges* style is on, which shows one
  object's own inside but never the object behind it.
  Suspected cause: `crates/mesh` deduplicated edges by position but kept every one, so coplanar
  diagonals survived; the `vs_edge` shader moved clip-space depth by a constant, which is ~90 mm of
  world offset at one metre and >1 m at five, so a far line overtook the near face in front of it;
  `edge_color` was a single dark constant; and the hidden pass compared depth with `Always` and
  nothing else, so it drew through every object.
  Tests: a coplanar quad drops its diagonal and keeps four boundary edges; a 90° fold keeps its
  shared edge; a cube yields twelve edges and eighteen in the diagnostic list; a triangular prism
  yields nine; an occluded drawable's edge slice is separate from the near one and carries its own
  stencil slot; the face pass owns the depth bias and stamps the slot; the hidden pass accepts only
  its own slot; the ink follows the background. ADR 0070 — `afeba77`
  `files: crates/mesh/src/lib.rs, crates/render/src/lib.rs, crates/scene/src/lib.rs`

- `[x]` **U43** the display styles the bar offers become real: *shaded with edges*, *shaded*,
  *wireframe*, *shaded with hidden edges* and *translucent*. Edges are derived data — one deduplicated
  edge list per mesh, cached in `crates/mesh` against the same derivation inputs as the mesh itself —
  and drawn as a line pass with a depth bias, because `PolygonMode::Line` is unavailable on Metal and
  a 1 px line cannot be widened (ADR 0059). *Shaded with hidden edges* draws the edge pass with
  `CompareFunction::Always`; *translucent* draws with blending and no depth write and orders objects
  by their centre, which is honest for a cabinet of flat panels; *wireframe* draws the edge pass
  alone. `ShadingStyle` lives in `crates/scene` as frame data and the renderer interprets it, so a
  test can build a frame without a GPU. The bar's buttons and the settings default stay in step, and
  a style change re-uploads nothing but the style. Tests: an edge list deduplicates a shared edge and
  keeps a boundary edge; each style maps to the pipeline state it promises; a translucent pass writes
  no depth; a wireframe frame draws no triangle. ADR 0070 — `fc585cc`
  `files: crates/mesh/src/lib.rs, crates/render/src/lib.rs, crates/scene/src/lib.rs`

- `[x]` **X9** a split viewport draws each camera in the wrong half: with two views stacked or four in
  a grid, orbiting, panning or picking in the top view moved the bottom one, and clicking an axis on
  the orientation widget in one view snapped its neighbour. Expectation: a view draws the camera its
  own rectangle belongs to, so a gesture and a widget click act on the view under the pointer, in
  both directions and in all four quadrants. Suspected cause: `ViewRegion::scissor` flipped the
  region's `y` as though the framebuffer grew upwards, while the pointer was tested against the
  top-left rectangles the shell paints; a one-view workspace hid it because the whole target is one
  region and a flip of it is the identity — `6690ae6`
  `files: crates/render/src/lib.rs, app/src/main.rs`

- `[x]` **U42** the workspace divides into views: the central area holds a layout tree of leaves and
  splits — one view by default, then *two vertical*, *two horizontal* and *four* from the bar, and
  any border between two views is draggable with a minimum size of 120 pt per side and a ratio
  clamped to 0.15–0.85. Each leaf owns its camera and its preset (*Front*, *Top*, *Right*,
  *Axonometric*), *Home* and *Frame all* act on the view under the pointer or on the active one, and
  the active view carries a thin accent frame. The layout, the cameras and the active leaf are view
  state in the shell and never reach the document; a preset writes yaw and pitch only, so switching
  views never moves the model. The orientation widget gains a *home* button that returns the active
  leaf to *Axonometric*, and an optional readout under it — `Pitch 32.1° · Yaw -51.7° · Roll 0.0° ·
  Ortho` — drawn only when the switch U40 added to the display-settings popover is on; the numbers
  come from `Camera::pitch`/`yaw` and `Projection`, formatted through `units`, so no new
  document data and no second source of truth. The renderer draws one offscreen target and one view
  per pass with a scissored region and a uniform slot per view, rather than one texture per view, so
  memory does not grow with the grid and egui keeps a single texture id. Tests: a split and a join
  round-trip; a drag clamps at both ends and never collapses a view; a preset produces the expected
  orthographic basis; four views produce four scissor rectangles that tile the area exactly; the home
  button restores the axonometric preset; the readout is hidden when its switch is off and names
  `Ortho` or `Persp` in step with the projection.
  Session notes: `viewport()` owns the single target and calls `resize` +
  `update_egui_texture_from_wgpu_texture`. A split view needs a scissored pass per leaf into the same
  target (`set_scissor_rect`), and `ViewportRenderer` writes one `CameraUniform` per
  `render_with_lighting`, so a slot array with a dynamic offset keeps one buffer. Respect ADR 0049 per
  leaf: an authored camera pins its own projection. Reuse `scene_build::home_camera` for a leaf's fit —
  `502f870`
  `files: app/src, crates/render/src/lib.rs, crates/scene/src/lib.rs`

- `[x]` **U47** a command palette on `Ctrl+K`: one search field over `CommandRegistry::specs()`,
  listing a command's label, its id and whether it is enabled for the current session; the chosen
  entry dispatches it with parameters built from the current selection, and an entry that cannot run
  says why instead of failing silently. The palette is the reference's "command search" and it costs
  no new command: the registry already carries 48 specs with a stable id, a label and a pure
  `enabled` check, so the work is a fuzzy filter, a keyboard loop (`↑`/`↓`/`Enter`/`Esc`) and one
  parameter builder per command family — node deletion, duplication, renaming and the view actions
  first, with the rest reported as "needs a selection" until a builder exists. Command history and
  the last-used list are session state, never document data. Tests: a prefix and a substring both
  find `node.delete`; a disabled command is listed but not runnable and explains itself; `Esc`
  closes without dispatching; a chosen entry dispatches exactly one command and one undo entry.
  Session notes: `CommandRegistry::specs()` returns `&'static [CommandSpec]`, `spec.id()` and
  `spec.label()` are the search fields and `spec.enabled(session, &params)` is the pure check;
  `crate::command::dispatch` in `crates/ui` is the one dispatch path. `Ctrl+K` is free — `F`, `O`,
  `G` and the drawing letters are taken, and `ui.input(|i| i.modifiers.command)` must not fire while
  a text field has focus.
  `8066ec8`
  `files: app/src, crates/ui/src`

- `[x]` **U41** the settings window and the one place the workspace is remembered: a *Settings*
  modal with the sections *Appearance* (theme dark/light/system, accent, UI scale — the control U40
  left without a surface moves here), *Viewport* (default display style, grid on and its
  step, edges, the view a new viewport opens with), *Ribbon* (background opacity) and *Shortcuts*
  (the existing table). The window is a view, not a document surface: a change applies at once and
  never touches the `.fcs`, and a scene saved by another machine carries none of it. The state is
  written as JSON under the operating system's config directory through a small `settings` module
  with an atomic write, the same shape `project` uses, so a crash during a save cannot
  leave a half-written file; a missing, unreadable or older file falls back to the defaults with the
  reason in the status bar instead of a panic. The same module gains the *Home* surface that the
  header's house button opens: new, open, the recent files and the empty template, drawn over the
  workspace and dismissed by Escape. Tests: a round trip through JSON restores every field; a
  truncated or unknown-version file yields defaults; a value outside a range is clamped on read; the settings never appear in a serialised document.
  `c83ace5`, `bbef3e2`
  `files: app/src, crates/ui/src`

- `[x]` **U40** the side panels become windows that fold and the viewport gets its floating cluster:
  the scene tree and the inspector each get a header row — a title, a count chip and a fold chevron —
  and folding them leaves a 26 pt vertical strip with the icon and the rotated title, which a click,
  a double-click on its edge or a drag outward restores. The tree keeps only the tree — no tools, no
  heading of its own — and still supports selection and the context menu. The view controls become a
  translucent cluster floating over the centre of the viewport, anchored `CENTER_BOTTOM` with a small
  offset: *orbit / pan / zoom* · *frame all / home* · the display-style buttons · the layout entry and
  the three-slider display settings popover, which also carries the *show projection and angles*
  switch that draws the pitch/yaw/roll and the projection word under the orientation cube (U42). The
  bottom status bar stays thin and holds only the armed tool, the gesture it expects, the counts and
  the last error, so the viewport starts at the scene and not at a wall of labels. A row of buttons is
  not foldable; only a panel with content is. Tests: folding and restoring a panel keeps its width;
  an armed container still names itself in the bar and clears from it; a closed panel draws no body;
  the status line names the armed tool and its gesture; the cluster is anchored to the bottom centre
  and does not move when the side panels resize; the settings popover toggles the angle readout —
  `4934ebf`
  `files: crates/ui/src/lib.rs, app/src/main.rs`

- `[x]` **X7** a ribbon button is one measured cell, so a caption never sizes it: the tool row of
  every tab draws buttons of one width and one height, whatever their caption and whatever the
  window width, and a caption that does not fit is elided with `…` instead of widening the button.
  A placeholder asset keeps the same cell and draws its caption as the face, so a half-drawn icon
  set has one rhythm. The vertical divider between two groups spans the whole body — the tool row
  and the caption band — instead of the 16 pt header hairline, and the header's own row follows the
  same rule: `File` and the icon buttons are one 26 pt control, and its hairlines are as tall as they
  are. Observed: the Sketch row had buttons from 41 to 83 pt wide, Rectangle was the widest and the
  Arc tool the narrowest, the divider stopped in the middle of the row, and a maximised window
  stretched every caption into its own width. Expected: one cell, one pitch, one divider height, and
  captions that read as a column. The cell is measured once per row from the window and clamped to
  a minimum and a maximum — the owner's second observation — and the minimum is what the longest
  Russian caption needs, which is the U49 requirement. Tests: every caption of the ribbon yields the
  same cell width and height; a caption past the inner width is elided; the Russian tool captions fit
  the narrowest cell; a placeholder occupies the same cell as a drawn icon; a narrow window gives the
  floor and a maximised one the ceiling; the group divider is as tall as the tool row plus its caption
  band; every tab's column count is right. ADR 0067 — `7d4895c`
  `files: crates/ui/src/icons.rs, crates/ui/src/theme.rs, crates/ui/src/toolbars.rs`

- `[x]` **U39** the ribbon replaces the strip that lives inside the scene tree: one row of tabs
  (*Furniture, Hardware, Model, Sketch, Scene, View*) sits under the header, and the body under it
  draws the tool groups of the active tab separated by vertical dividers, heading each group
  underneath in 10.5 pt caps. A tab whose every group is empty is not drawn at all, so no greyed
  "coming soon" tool ever appears; the tab that is open is the accent, a collapsed ribbon keeps only
  its tab row, and clicking the active tab or double-clicking its label collapses and restores the
  body. The groups map onto the actions that already exist — Sketch: line, polyline, arc, rectangle,
  circle, close, cancel; Model: cube, cylinder, sphere, cone, extrude; Scene: panel, assembly,
  camera, light; View: frame all, projection, grid — and the numeric fields (primitive size,
  extrusion height) become a labelled field inside their group rather than a floating row. A button
  in the ribbon is a *labelled* button: a 22 pt icon over a 10.5 pt caption, on a 48 pt row, with the
  group's own 14 pt caption underneath, so the body is about 90 pt tall like the reference the owner
  showed. `theme::RIBBON_ROW_HEIGHT` grows to 48, `theme::RIBBON_CAPTION_HEIGHT` is added, and a new
  `icons::ribbon_button` draws icon-plus-caption; `icons::tool_button` stays the icon-only button for
  the header, the panel headers and the floating viewport cluster, because a caption there would
  double a 26 pt row. The armed drawing tool or primitive still draws pressed, and the creation chip
  moves to the status bar (U40). Everything is view state: no command, no schema, no undo entry.
  Tests: every implemented action appears in exactly one group and every group has at least one
  action; an empty tab is not drawn; collapsing keeps the tab row; the pressed tool and the disabled
  extrude hint survive the move; a labelled button paints both its icon and its caption.
  — `36a9763`

- `[x]` **U38** the window reads as one frame: one theme owns the colour and the rhythm, and chrome
  is separated from content. `crates/ui/src/theme.rs` holds the palette (chrome, surface, panel,
  control, line, text, dim, disabled, one accent, danger, warn), a 4 pt spacing step, row heights, one
  rounding and one type scale, and `install` applies the same style to both of `egui`'s variants so a
  system light preference cannot leave half the window in the stock palette. `header.rs` draws one row
  — mark, *Z3L*, *Home*, *File*, *Save*, *Undo*, *Redo*, the open tab with its unsaved dot, and
  the gear pinned to the far edge with `Sides` — and returns a `HeaderAction` the shell performs, so
  the row owns no document state; the window keeps its system frame, so no window buttons are drawn.
  The status text, the view controls, the work plane and the UI scale moved out of the viewport's first
  row into a bottom `status_bar`, drawn from a snapshot that applies its one action after both sides
  have drawn. The scene tree and the inspector lost their stock headings for a themed title and
  hairline. New assets: `assets/logo.svg`, the `window` theme (`minimize`, `maximize`, `restore`,
  `close`, drawn for a future frameless mode) and `actions/{file-save,undo,redo,settings}`; `view/home`.
  ADR 0063 (theme) and 0064 (header) — `c7ad880`
  `files: app/src/main.rs, crates/ui/src/toolbars.rs`
- `[x]` **U29** an arc inside the polyline: the Polyline tool appends either a straight segment or a
  two-click arc, and a chain that mixes both still closes and extrudes. The arc leaves the last
  vertex: the first click is the point it passes through, the second is its end, and the next
  segment starts where the stored arc actually ended. `DrawDraft` therefore stops holding a point
  list and holds the segments it has built, so `to_path` becomes a rebuild and every vertex after an
  arc is the stored `end()`, not the raw pointer point. That last rule is the trap: `arc_through`
  rounds centre, radius and angle to whole document units, `Path::assemble` tolerates a 1 µm joint
  while `Contour::assemble` demands exact equality, so a chain built from unrounded clicks can draw
  in the viewport and then fail `to_contour` — the only way to an extrusion. The draft also needs a
  third state, an arc waiting for its end, which `push`, `undo` (cancel the pending arc before the
  last segment), `is_complete`, `preview_path` and `size_label` all have to know; closing still adds
  one straight segment from the last stored end to the first stored start, and the pointer keeps
  snapping to the first vertex to close. A dragged bulge and a tangent continuation were rejected
  for now: the gizmo owns clicks, not drags. No document change — no schema, no command, no undo
  entry — and ADR 0048 gains one sentence saying a drawn vertex follows the stored arc end. Tests: a
  path whose arc end misses the next line by one micrometre converts through `to_contour` and by two
  is refused, a draft mixes both kinds and closes, an arc endpoint becomes the next vertex, undo
  cancels a pending arc, and the commit is still one `object.path.create`.
  Shipped as one draft of segments with Alt+click arcs — `ad95254`
  `files: crates/ui/src/contour_edit.rs, app/src/draw_gizmo.rs, crates/model/src/contour.rs`
- `[x]` **X2** a valid contour with more than 1024 sampled points cannot become an extrusion.
  Observed: the command now refuses it with "one extrusion cap holds at most 1024", where before
  A6 it was stored and drew nothing. Expected: any simple ring the user can draw becomes a solid.
  Cause: one extrusion cap is one document face, capped by `MAX_FACE_VERTICES`; the ring samples at
  50 µm, so a smooth ring of a few turns exceeds it while the ring itself is legal (at most 256
  segments). `object.collapse` fails on such an object and `object_mesh` cannot draw it. Fixed by ADR
  0062: the chord is 1e-4 of the shape's diagonal above a 0.05 mm floor, and a ring that still
  overflows is re-sampled coarser within a bounded search — `cb89f2e`
  `files: crates/param/src/profile.rs`
- `[x]` **U28** mass and one projection: `fill-opacity` is allowed (still no `defs`, `mask`,
  `clipPath`, gradient or CSS), so a passive face fills at 12–18 % and the result or changed geometry
  at 45–60 % under the heavy outline. The 18 drawn icons were redrawn inside the fixed `3..21`
  footprint at 20–45 % coverage on the one published axonometry; `STYLE_GUIDE.md` §5, §7.1, §7.3,
  §7.4, §9 and §15, `README.md`, `AUDIT.md`, the draw-icon skill and `crates/ui/src/icons.rs` carry
  the numbers, and a test reads footprint and coverage off the rasterised alpha. ADR 0055 — `42f6cde`
  `files: assets/icons/STYLE_GUIDE.md, crates/ui/src/icons.rs`

- `[x]` **U27** the theme reaches the icon: `icon_widget` rasterises an embedded white master with
  `egui_extras` at `pt × pixels_per_point`, bakes `WidgetVisuals::fg_stroke.color` into the pixels,
  caches a `TextureHandle` per `(uri, px, colour)` and paints it through `Painter::image`; the frame,
  hover/press and disabled alpha come from the same widget visuals a text button uses. Tools draw at
  20 pt and inline buttons at 16 pt; the 18 masters and the format docs say `#fff`, and the toolbar
  tests read the accessible name instead of `Image`'s alt text. The pixel test draws one icon in both
  themes and asserts the theme colour, one alpha silhouette and `round(pt × ppp)` at 1.0, 1.25 and
  2.0. ADR 0055 — `84a4675`
  `files: crates/ui/src/icons.rs, assets/README.md`

- `[x]` **U37** a cutout ring is edited in the viewport: `ContourTarget::Cutout { panel, machining }`
  reads the ring from `panel.machining_by_id`, `ContourEdit::apply` rebuilds the record through one
  `panel.machining.update` while keeping the anchor and the `CutoutDepth`, and the cutout card puts
  *Edit contour* beside the ring summary. `ContourEntry` names the editing, busy, ready and
  single-selection states, so the outline and the cutout never both claim the one live edit. Tests:
  an edit is one revision and one undo entry, the anchor and depth are unchanged, and a ring outside
  the core is refused while the draft stays — `65b1d31`
  `files: crates/ui/src/machining/cutout.rs, crates/ui/src/contour_edit.rs`

- `[x]` **U36** a rectangle panel outline becomes a ring once: `PanelOutline::Rect` stores corners and
  bows (`crates/model/src/panel/mod.rs:49-107`) and has no ring to edit, so *Edit contour* is offered
  only for a panel that is already a ring (`:194-207`). Add `panel.outline.to_contour`
  (`crates/engine/src/panel_cmds.rs`) that bakes the current outline through `Panel::nominal_contour`
  (`crates/model/src/panel/contour.rs:165`) in one revision and one undo entry, then opens the ordinary
  edit mode. The hard part is banding: a ring panel cannot keep `EdgeBanding` or `CornerBanding` (the
  loader refuses `ContourWithBanding`, `crates/model/src/panel/mod.rs:899-903`), so the command
  translates each edge band and each corner band into the ring segments `contour_with_sources_for` says
  it produced, and refuses with a readable reason when a corner band has no unique ring source. The card
  warns that the corner and bow parameters are gone; undo brings them back. Tests: the ring keeps the
  outline bounds; the converted banding names the same segments; undo restores the rectangle with its
  features; a second conversion is refused. ADR 0061 — `8ae7de5`
  `files: crates/engine/src/panel_cmds/panel.rs, crates/model/src/panel/contour.rs`

- `[x]` **U35** the path gizmo: the contour gizmo painted every draft as a closed ring and put a handle
  on each segment start, so an open chain lost its last point and no free end could be grabbed.
  `ContourGizmo` now paints a `ContourDraft`: a closed ring and a closed chain paint as
  `Shape::closed_line`, an open chain as `Shape::line`, and the open end gets a `PathCorner::End`
  handle. Handles, the drag and the arc projection are addressed with `PathCorner`, so a drag on the
  last point edits the last segment and the free start and free end project against their one
  segment. The object card offers *Edit contour* for a path as well as a constructive object — `f73a8ab`
  `files: app/src/contour_gizmo.rs, crates/ui/src/object_card.rs`

- `[x]` **U34** the path edit mode in the editor: `ContourTarget` gains `Path(Id)` and `ContourEdit`
  holds a `ContourDraft` that is either a ring or a chain, so an open line or a circle drawn by the
  tools has an editor. Moving, splitting and resetting a chain go through the model's `PathCorner`
  helpers, `apply` dispatches one `object.path.replace`, and `start`, `is_editable`, `is_dirty`,
  `reset` and `retain_contour_edit` keep their meaning for both drafts. The open chain is painted
  and dragged by the path gizmo of U35; the ring gizmo ignores a chain draft — `3970c0b`
  `files: crates/ui/src/contour_edit.rs, crates/ui/src/lib.rs`

- `[x]` **U33** path edit math in the model: a ring names a corner by the segment that starts on it,
  which wraps, so an open chain's last point had no name. `PathCorner::Start` and `End` name a corner
  explicitly; `Path::move_corner_at`, `split_segment_at`, `remove_segment` and `close` share
  `with_corner`, `join_corner` and `split_document` with the ring code. Ids are never reused,
  `Path::rebuild_as` keeps the counter while `close` flips the flag, a removal joins the neighbours at
  the previous end, and `close` refuses a bridge that would cross the chain (ADR 0060) — `7d6ca68`

- `[x]` **X5** a selected line, contour or circle is invisible: a selection tint moved a chain's
  channels by less than the eye resolves, and a one-pixel `LineList` cannot be widened in wgpu. A
  selected chain now takes one explicit `SELECTION_LINE_COLOR`, and the shell keeps the selected
  chains of the frame it just uploaded — after the drag preview — and repaints them over the viewport
  image: a dark 3.5 pt underlay under a 2.25 pt bright stroke. A pure `selection_outline` projects the
  stored points and cuts a chain behind the camera; the renderer keeps its one-pixel pipeline
  (ADR 0059) — `0e289e0`

- `[x]` **U32** a new flat figure pivots at its centre or at its first point: `Path::creation_pivot`
  and `Contour::creation_pivot` return the local bounds centre for a closed figure and the start of
  an open chain's first stored segment; the midpoint is summed in `i128`, so two extremes near the
  coordinate limits cannot overflow, and a flat figure's pivot lies on `z = 0`.
  `Project::add_object_with_pivot` is the only creation path that takes a pivot, `add_object`
  delegates with `Pivot::ZERO`, the path and extrusion commands use it, a replacement leaves it
  alone, and an older file that stores no pivot loads with zero. ADR 0058 — `bef8527`

- `[x]` **U31** a child is created through an explicit arm: `Editor` holds `creation_parent`,
  `creation_target(project, armed)` falls back to the root when the armed id vanished, the container
  menu and card arm a group or an assembly, and the strip shows *Adding to: Frame ✕*; Escape and the
  container's removal clear the arm, while a primitive resolves its parent at the click — `478ba44`

- `[x]` **X6** the top and bottom views look at an angle to their plane: `MIN_PITCH`/`MAX_PITCH` are
  ±85° and `look_from` clamps to them, so a click on the Z ball left the camera five degrees off
  vertical and the grid, the work plane and the drawing all skewed. The limits are now `±FRAC_PI_2`;
  `right()` is analytic, `(-sin yaw, cos yaw, 0)`, the exact limit of the old `forward × Z`, and
  stays unit at the pole; `up()` is `right × forward` with no fallback; `view_matrix` uses `self.up()`,
  so an authored camera's pinned up is not overwritten. Tests cover both poles, the centre ray, the
  target projection, the work plane, the widget flip and an orbit off the pole. ADR 0057 replaces the
  five-degree clamp of ADR 0019 (`Accepted; pole clamp superseded by 0057`) — `7b0a02e`

- `[x]` **U30** the armed tool is highlighted: `icons::tool_button` takes `on: bool` and draws
  `Button::selected`, which egui paints with `visuals.selection.bg_fill`, and the text fallback
  takes the same flag. `ToolActivity` names the two arming tools and the pure `tool_activity`/
  `is_armed` selectors press exactly one button; the strip takes `active` and the editor derives it
  from the running draft or the waiting primitive. A one-shot creation never arms. The duplicate
  "Draw" row is gone, so the strip is the only creator; toggled-on stays a theme state, not a second
  SVG (ADR 0055) — `78b4d76`

- `[x]` **X4** every creation tool lands at the scene root: `creation_root(project)` is the only
  default parent, `ToolAction` carries no parent and `drawing_parent` is gone, so a selected nested
  assembly receives none of the six creations; `extrude_path` stays a sibling of its path. ADR 0056
  supersedes the parent rule of ADR 0052 — `c135511`

- `[x]` **X3** the projection toggle draws the mode it is in, not the one it switches to: the icon
  and the hint come from one pure `projection_button(Projection)`, so a perspective view shows the
  perspective glyph and the hint names the switch; a table test covers both modes and the
  authored-camera disable stays where it was — `9bebec0`

- `[x]` **V1** a primitive keeps the parameters that built it: `Geometry::Primitive(Primitive)`
  stores the shape and its parameters, `crates/model/src/primitive.rs` validates them on construction
  and on load, `crates/mesh/src/primitive.rs` derives the mesh, `object.primitive.create` stores the
  recipe and `object.primitive.replace` edits it in one revision and one undo entry;
  `object.collapse` bakes either a constructive or a primitive payload. Schema 18, the
  `scene-v18.fcs` golden and ADR 0054; a cube keeps six faces and only the curved shapes carry a
  face count — `56b876c`

- `[x]` **U26** the toolbar icon rollout: cube, cylinder and sphere (`97ee5ce`), then panel,
  assembly, camera, light and extrude; the viewport strip draws frame-all and the projection toggle
  from `view/*`, and one test rasterises every drawn asset as a 24 grid SVG — `3fd6ed1`

- `[x]` **P3** `STATE: task=` must name the first unfinished task in `## Now`: `first_unfinished`
  takes the first not-`[x]` line there, a later task is a violation that names the skipped one,
  `## Bugs`/`## Next` stay outside the order, and a stray `[x]` in `## Now` keeps its own error —
  `0190f91`

- `[x]` **P2** `updated=` is a `YYYY-MM-DD` calendar date and never earlier than the `base` commit's
  date: `calendar_date` checks the shape and the month, `Git::commit_date` reads `%cs`, and the
  comparison runs only when the base resolves — `38057a2`

- `[x]` **P1** `cargo xtask status` prints `head <short hash>` and, while `state=doing`, the note's
  `task`/`now`/`blocked`/`run` block, so an interrupted session resumes in one command: `Summary`
  carries the parsed note and the head commit, and only a backtick pair wrapping a whole note value
  is unwrapped — `b03e88b`

- `[x]` **S4** revision-keyed evaluation cache: `(Revision, Id)` to evaluated body and mesh in
  `mesh`; `scene_build` and `object.collapse` share one evaluator and a rebuild touches
  only changed nodes. The key is the node id plus the derivation inputs, because the revision is
  document-wide and would miss on every edit; `finish` prunes unvisited nodes — `42fc9a6`
- `[x]` **U23** extrude a selected closed path: a height field and one Extrude button in the Bodies
  panel, `Path::to_contour` under `object.extrude.create`, the body a sibling at the path's
  placement, and an open path refused with a readable reason — `098b4a3`
- `[x]` **U22** cylinder and sphere: `Mesh::cylinder` and `Mesh::sphere`, their `PrimitiveKind`
  variants and three Primitive-panel buttons — `49a8246`
- `[x]` **U21** a primitive from its panel: an edge-length field, a Cube tool that arms a placement,
  and one `object.primitive.create` where the work plane is clicked — `b1912b4`
- `[x]` **U20** the scene tree only shows and restructures: every create button and `TreeAction`
  variant is gone and the toolbar strip is the only creator — `8a099f1`
- `[x]` **U19** fill the toolbar panels: five contour tools, four scene creators, the cube and the
  extrude, each a hinted icon button with a text fallback and shared shortcuts — `14b2c76`
- `[x]` **U18** themed toolbars: `ToolPanel` and `Toolbars` group the tools by theme as collapsible
  sections, with a hinted tool button and a text fallback — `d38046b`
- `[x]` **U17** commit a drawn path: one `object.path.create` on the work plane, the node selected
  and the tool reset, in one undo entry (ADR 0052) — `a8e75b6`
- `[x]` **U16** the viewport preview: `DrawGizmo` draws the draft, the snap marker and a live size
  while it owns the pointer, and the strip starts each tool — `b203763`
- `[x]` **U15** the drawing tools: line and polyline, an arc, a rectangle and a circle each build a
  `Path` through `Path::polyline`, `arc_through`, `rectangle` and `circle_through` — `5c487dd`
- `[x]` **U14** a drawing draft in the UI: `DrawDraft` collects plane points, undoes the last
  action, closes into a ring and converts to a `Path`, with the document untouched — `307d745`
- `[x]` **U13** snapping on the work plane: a draft end, an axis lock and the 10 mm grid as pure
  functions, with deterministic ties and table tests — `6d64dc7`
- `[x]` **U12** the work plane: `WorkPlane` maps the pointer onto XY, XZ or YZ from the six standard
  ortho views, world XY otherwise, with a strip label — `6c61962`
- `[x]` **U11** orthographic ↔ perspective as view state: `Camera::toggle_projection` keeps the
  visible height, the strip has a button and `O`, and an authored camera is untouched — `c195d45`
- `[x]` **U10** shape constructors: `Path::rectangle` from two corners, `Path::circle` as four
  quarter arcs and `Path::arc_through`, with degenerate input refused — `13c90b3`
- `[x]` **U9** `object.path.create` and `object.path.replace`, one undo entry each, with ADR 0048 and
  the path payload in the geometry document — `546fb28`
- `[x]` **U8** pick a path: `SceneFrame::pick` measures the ray-to-segment closest approach and
  returns a document `Id` within six viewport points, through one shell helper — `7c544a5`
- `[x]` **U7** draw a stored path: a `Polyline` line primitive in the scene frame, the renderer's
  shared line pipeline, and the shell's sampling of a `Path` into a chain with its bounds — `9ce56be`
- `[x]` **U6** a path object: `Geometry::Path(Path)` at schema 17, with `Project::object_path` and
  `Project::set_object_path`, its chain extents in the node bounds, and older files still
  loading — `847cbbb`
- `[x]` **U5** `Path::to_contour`: a path becomes the ring a panel or an extrusion needs only when it
  is closed and simple, otherwise a readable error — `1c74ea5`
- `[x]` **U4** a flat contour value: `Path` is an ordered chain of line and arc segments with stable
  ids, open or closed, at least one segment, joints meeting within a micrometre and one chain per
  path; tests for a single segment, an arc, an open polyline and a broken joint — `25e330f`
- `[x]` **U25** the contour icon set: `line`, `polyline` and `arc` as flat constructions with
  control points, `rectangle` from two opposite corners, `circle` from its centre, `close` as an
  open chain joined by a heavy segment and `cancel` as the service X; every file reads at 16 px on
  the 24 grid — `d122b85`
- `[x]` **U3** UI scale: a 75–200 % slider in the viewport strip bound to `ctx.set_zoom_factor`, so
  icons are rasterised at the new pixel size instead of stretched, and egui's keyboard zoom stays
  visible in the slider — `152a514`
- `[x]` **U2** icon resources and icon buttons: `egui_extras` with the `svg` feature embeds
  `assets/icons/**` as one module per theme; the shell installs the SVG loader, and `icon_button`
  draws at a fixed 16 pt tinted with the theme text colour, falling back to its text label while an
  asset is empty — `2b453a0`
- `[x]` **U24** the icon contract: one ink on a 24 grid, three families (geometry, view, service), the
  service grammar and its `actions` theme, ADR 0047, and `AGENTS.md` §4.12 plus the `draw-icon` skill
  so the guide is read only while an icon is drawn or edited — `e473342`
- `[x]` **U1** the icon resource tree: `assets/icons/` with one directory per toolbar theme and one
  zero-byte SVG per icon (contour, primitives, bodies, scene, view — 21 placeholders), plus
  `assets/README.md` with the naming, the 24 × 24 grid, the geometry-only format and the empty-file
  fallback — `19fbb49`
- `[x]` **D7** the panel card lists and edits machining from the descriptor table: common operation
  chrome (fold, kind and anchor, reorder, remove) with a section module per kind, an add menu built
  from `MACHINING_DESCRIPTORS` and grouped by category, diagnostics naming a `MachiningId` shown with
  their operation while the Diagnostics section keeps the panel-wide ones, and the open rows kept as
  card view state — `b067bc4`
- `[x]` **D6** the machining pipeline: `CompileMachining` and `OpEffect` (cut region, subtract, add,
  attachment), a `PanelPlan` that folds operations, and a static descriptor table with kind,
  category, stage, capabilities and default; the panel builder contains no kind match, and a
  post/deform stage stays reserved for the deferred bend — `0f1a58a`
- `[x]` **D5** a typed machining list: ordered `Machining` records with stable `MachiningId`s, a
  tagged `MachiningParams` and shared face/edge anchors; `panel.machining.add/update/remove/move`
  replace `cutout.create`, schema 16 writes the record form while legacy cutout entries still load —
  `d87a726`
- `[x]` **D4** one panel outline source: a rectangle keeps its corner and bow parameters as a contour
  generator, a contour panel stores the ring, both produce a `geom::Region`; `PanelGeometry` derives
  core and overall from the region, and no machining code branches on the outline kind —
  `67ccca2`
- `[x]` **G2** exact 2D region booleans on `Contour` rings: union, difference and intersection, used
  to union through cutouts and subtract them from the core instead of the rectangle-only tracer;
  `geom::region` traces the boundary of the set and keeps rings exact — `a0a8e94`
- `[x]` **G1** `geom::Region` holds exact `Contour` rings (outer and holes): rectangle constructor,
  bounds, area, containment and sampling, with the rectangle boolean helpers still passing — `c3c00a4`
- `[x]` **S3** one contour conversion: `crates/param/src/profile.rs` turns a document ring into an
  analytic contour, a sampled `geom::Region` and a `kernel::Profile`; the rectangular core, shaped
  core, cutout tool and constructive extrusion share one sampler and one chord tolerance, and
  `Contour::new_with_tolerance` accepts the one-micrometre joint a stored ring can close to — `82bd63b`
- `[x]` **A7** the contour panel and the contour edit mode are written down in `docs/domain/` and
  ADR 0042: the outline variant, the anchored ring, ring banding, the cutout ring rules and the
  working-copy edit mode — `020a6cb`
- `[x]` **S2** one domain-free solid plan: `SolidPlan` is a base extrusion plus boolean steps, a
  `PlanBuilder` assembles it, and one evaluator drives both the kernel and the analytic
  single-extrusion backend; panels, bands, cutout tools and constructive objects compile to it,
  `object.collapse` keeps the exact mesh, and ADR 0041 records the boundary — `bd33056`
- `[x]` **S1** decompose `crates/model/src/lib.rs` by responsibility: one module per value family,
  panel rules split into geometry, banding and machining, `Project` split into wire, error, derived
  queries and command families, tree traversal in one place; public API, serde and behaviour
  unchanged — `43583b4`
- `[x]` **D3** a cutout by an arbitrary contour: `CutoutShape::Contour`, kept inside the core, through
  and blind, the tool built by extruding the sampled ring; the schema moves to 14 — `2167e2b`
- `[x]` **D2** the contour panel card: the ring summary, the material-driven thickness, the material
  and one banding row per ring segment through `panel.ring_banding.set`/`clear`, no corners, bows or
  cutouts, an `Edit contour` entry; a missing ring-band material is a diagnostic — `f88a995`
- `[x]` **A6** contour edit commands: `panel.outline.set` and `object.contour.replace` share their
  `enabled` check with `run`, validate the ring before the document changes, and record one undo
  entry per apply; a contour too detailed for one extrusion cap is refused instead of stored — `6f3e82b`
- `[x]` **X1** a concave contour cap drew a flap triangle across the notch: `object_mesh` fanned
  every face, so the cap of an extruded object left its own contour; faces are ear-clipped now —
  `a2859fc`
- `[x]` **A3** the contour edit mode: enter on a panel outline or an object contour, edit a working copy
  in the viewport with handles and a preview, leave by applying one command or by cancelling — `1428441`
- `[x]` **A5** contour edit math: move a corner, trim, split, and rely on the segment ring — `dda986c`
- `[x]` **D1** a panel whose outline is a contour ring, banding per ring segment — `d9827ed`
- `[x]` **A4** stable ids for contour segments — `ea3153a`
- `[x]` **A2** contour as a ring of segments — `0833b4c`
- `[x]` **A1** the contour segment type — `e7551ca`
