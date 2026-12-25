# AGENTS.md: guide for AI agents and contributors

Z3L is a free, source-available, native 3D editor for **cabinet furniture**, written in **Rust only**. The user sets dimensions, panels, materials and hardware; the editor builds a parametric 3D model and, later, drawings and CNC programs. The quality bar for interaction is Blender: smooth, native, predictable. Read `BRIEF.md` for the owner's goals and constraints, and `PROJECT.md` for the product and the crate map.

The application is a native binary: `wgpu` for graphics, `egui`/`eframe` for UI. **No Electron, Tauri, webview, JavaScript or TypeScript — never**, not as a dependency, build step or packaging target. The product name is always **Z3L** in user-facing text, and it is read from one constant per surface rather than written into a sentence twice (`docs/philosophy.md`, ADR 0135).

This file is the constitution. Where a task or a habit conflicts with it, this file wins: ask the owner instead of bending a rule.

## 1. Orientation

Opening a session is cheap by design: read the plan, not the codebase. Start with
`cargo xtask status` (or `plan/STATUS.md`, whose first line is the same state). Then:

1. `plan/STATUS.md` — the `STATE:` line and the `Next` section.
2. `plan/SESSION.md` — only when `state=doing`; it names the live step and the next command.
3. `cargo xtask task` — the task `STATE:` names, in full; `task <ID>` for any task, `--md` for the
   agent form, `--paths` for one file per line, `task list` to enumerate the work order. **Read it
   instead of grepping `plan/*.md`, `docs/` or `git log`**, then read the files it names and their
   direct callers. Do not scan the workspace; if the hint is wrong, fix the hint.
4. Only then the documents the task itself needs.

Before reading a large file, check `plan/map.md` for the anchor; read the range around it, not the
whole file. If the anchor is wrong or missing, fix the row — the map is a contract, not a suggestion.

`plan/debt.md` and `plan/questions.md` are reference files: search them when the task touches their
area, never read them at start — the task report already quotes the entries that name the task's
files. `plan/notes/<ID>.md` is the research note of one task: it is where a session writes what it
measured, decided and ruled out, and the task report prints it, so the next session does not repeat
the search. Template: `state-contract/templates/NOTE.md`. `plan/refactor.md` is the same kind of
file: the design rules, the audit procedure and the subtask template for the design-rules refactor
(task S7). `plan/rename.md` is a fourth and the only one that outlives its task: it is the record of
the rename that landed at `d4a56f3` (R1), so it is read when a change adds a surface that carries the
product name, never as a procedure to take. `plan/archive/done.md` is history; `git log --oneline`
replaces it.

Answering the next step has its own procedure (§1.1); it never re-derives the state from the code.

**Owner scenes and references live in fixed folders; never search the filesystem for them.**

- **Reference scenes folder:** `/home/alx/projects/vibe-pro/z3l/local/scenes/` — search here for the etalon and
  reference scenes (`etalon/etalon-scene.z3l` and its `etalon/work/` copies plus `etalon-render.png`,
  `72.z3l`, `kitchen-original-20261216.z3l`, `studio-work/`).
- **Reference images and screenshots folder:** `/home/alx/Pictures/` (owner's reference renders and
  photos such as `studio-still-life*.png`, `kitchen-photo_no_ai.png`) and `/home/alx/Pictures/Screenshots/`.
- **Owner's saved scenes folder:** `/home/alx/Documents/Z3L/` (when the owner names a scene without a path,
  look there first: `still_life` is `/home/alx/Documents/Z3L/still_life.z3l`).
- **Blender reference scene sources:** `/home/alx/projects/vibe-pro/z3l/local/studio-blender/`.

Stream worktrees reach these folders by their absolute location. Do not spend turns running `find` over
`/home/alx` or `/tmp` looking for scenes or reference images.

**Ask the knowledge base before building.** `cargo xtask kb <words…>` is a deterministic lexical
lookup over the generated index at `docs/knowledge/index.md`: every registered command id, class
row, plan map row, ADR, domain chapter and skill carries a stable anchor, a source path and the
paths it cites. It answers where a mechanism lives and which decision explains it before code is
read or invented, and `.pi/skills/project-knowledge/SKILL.md` is its procedure. Regenerate the index
with `cargo xtask kb --write` whenever a command, class row, map row, ADR, domain section or skill
is added or renamed; `cargo xtask kb --check` runs in `cargo xtask ci` and refuses a missing entry.

**Prior art is one command.** K3-Mebel is the program whose behaviour our domain follows, and its
documentation answers what the tree cannot: what a groove is in a workshop, which operation stores a
tool, what an end treatment's numbers mean. `cargo xtask k3 <words…>` searches that documentation,
`k3 --titles [word]` lists its pages and `k3 --page <title>` prints one. The corpus is the owner's own
collection of those public pages, checked in at `k3Wiki/k3_wiki_cache.jsonl` so no session depends on
a folder elsewhere (`K3_WIKI_PATH` and `--path` still point the command at another copy), and §4.6
still rules: study the behaviour and the look, cite the page in `plan/notes/<ID>.md`, and copy none
of it into the program, its data files, its tests or its interface text.

**The nomenclature base is the second corpus.** Where the wiki answers "what is a groove", the
workshop's SQL library answers "what facts does a workshop keep about what it buys", and its 54
tables are a checklist prose does not give — a size, a grade, a supplier's article, a price that
varies by length. It is attached from a **copy** in a throwaway container and read read-only;
`docs/research/k3/NOMENCLATURE_DB.md` is the runbook and its §3 is the rule for when the base is worth
opening, which is never for our own schema (§4.9). §4.6 rules over what may leave it.

**Writing the plan is a command too.** The agent changes `plan/BACKLOG.md`, `plan/STATUS.md`,
`plan/SESSION.md` and `plan/notes/<ID>.md` with `cargo xtask task add|start|set|step|note|close|
reopen|take|defer|unstart|drop|phase` and `cargo xtask state set`, never with a text edit. The commands splice only the lines
they own, validate the result with the gate *before* writing, take `--dry-run`, and refuse instead
of leaving a broken plan (ADR 0085). The owner may still edit a file by hand; the format is the
same.

| Read | Why |
|---|---|
| `PROJECT.md` | Vision, domain vocabulary, crate map, milestones |
| `plan/STATUS.md` | `STATE` line, where we are, index of the other plan files; rewritten after every task |
| `plan/BACKLOG.md` | One line per task: id, order, status, file hint |
| `plan/SESSION.md` | The live task while `state=doing`; template in `plan/SESSION.template.md` |
| `docs/decisions/` | Why the kernel, the units, the vendored crate and the panel frame are what they are |
| `BRIEF.md` | The owner's goals, constraints and preferences (Russian) |
| `crates/<name>/src/lib.rs` | Each crate's doc comment states its layer and job |
| `xtask/src/main.rs` | The layer map that `cargo xtask layers` enforces |

### 1.1 Answering the next step

The contract is a template, not prose duplicated here: read
`state-contract/templates/AGENTS.section.md` before answering a request for the next step. In short:
`STATE` and `## Now` decide the answer, an interrupted session resumes at `now:` instead of starting
over, and a broken plan is repaired with the tool (`--repair` on a write) rather than answered around
or edited by hand. The plan declares the streams beside the state line (`STREAMS: agent=J catalog=O
prototypes=Q render=Y,L import=I core=A,B,C,D,E,F,G,H,K,M,N,P,R,S,T,U,V,W,X`), with `cargo xtask state
streams <key>=<letters> …` as the line's only writer: `state=` and `task=` are the `app` stream's —
the primary checkout's on `dev`, which is the merge center and works no task (ADR 0359) — and each
declared stream is read from its own `[~]` entry, its own `plan/SESSION.<key>.md` and its row in
`cargo xtask status` (ADR 0176). A question about the current or next tasks is answered for the
stream this checkout serves — the branch names it — and opens with that stream's name; never as six
lists merged into one, and never for another stream's entries.

### 1.2 Reading code with the language server

The session carries a project MCP server `rust-analyzer` (`.pi/mcp.json`). Find its tools with
`tool_search` (`mcp__rust-analyzer__rust_analyzer_*`) and prefer them over reading files to learn a
signature or to find callers: `references` for every user of an item, `definition`/`hover` instead
of opening a file, `symbols` to outline a large one, `workspace_diagnostics` after an edit.
`rust_analyzer_rename` returns edits and writes nothing: apply them with `edit`. Keep `rg` for
strings, TOML, docs, `plan/` and anything the compiler does not index; `plan/map.md` still says
where a feature lives.

### 1.3 Designing the interface

Before changing anything under `crates/ui/` or the app chrome in `app/src`, read
`.pi/skills/ui-design/SKILL.md`: it carries the procedure, the invariants and the review form. Its
`references/checklist.md` is the rubric and `/ui-review` runs it over a diff. The interface audit in
`.pi/skills/ui-design/references/audit.md` is mandatory before and after adding or changing any
panel, card, form, dialog, menu (a context-menu row above all), button, field or shortcut: the
pre-flight audit goes in the task note before the first edit, the post-flight audit before the task
is called done. The ownership map is `.pi/skills/ui-design/references/surfaces.md`, an index into
`surfaces-cards.md`, `surfaces-render.md`, `surfaces-materials.md` and `surfaces-tools.md`; read the
matching area, not the whole table. `references/render-screen.md` is the unapproved Y60 proposal,
not a live specification until the owner approves it. A context menu carries only the actions the object under the pointer owns and an
engineer expects there; a new form, button or menu row that was not audited is not finished.
**A new kind of object ships with its creation control.** A feature that introduces a new body, part
or document entity is not finished until the interface has a control that creates one — a ribbon
cell, a creation gesture or a card button that dispatches the create command in one undo entry — in
the same change. A create command reachable only through the API, a raw parameter form, or an
`Api`-only inventory row with a debt note is not delivered; the control gets its inventory row, its
icon when it is a ribbon cell and its interface audit like any other surface. Two
parts of that work have their own procedure: read `.pi/skills/place-capability/SKILL.md` when a
command id or a place is added, renamed or removed — the inventory row, the places, the context,
the key, the icon and the atoms it consumes — and `.pi/skills/design-operation/SKILL.md` when a
gesture or a mode appears — the state machine, the preview, the typed number, the cancel, the one
undo entry, the feedback budget and the cursor. Scene work has its own procedures: read
`.pi/skills/render-photo-staging/SKILL.md` before staging or iterating a photographic render,
`.pi/skills/headless-recipe-workflow/SKILL.md` before editing a scene through `z3l run` or any
headless recipe, `.pi/skills/panel-geometry-feature/SKILL.md` before adding or changing a
kernel-backed panel feature, `.pi/skills/body-family/SKILL.md` before adding or changing a document
body family (bent panel, profile, plinth), `.pi/skills/visual-render-check/SKILL.md` before judging a render, a
viewport picture or a suspected image defect, and `.pi/skills/scene-clean-materialize/SKILL.md`
before cleaning an imported or messy scene. Read `.pi/skills/material-authoring/SKILL.md` when authoring or tuning a render material: the
family ranges, the decor scale and fibre axis, the coat and normal choices, and the preview/render
check; read `.pi/skills/material-library/SKILL.md` for the asset, texture, emboss, external-library
and package operations through the `z3l materials` command line and the MCP `materials` tool. Read
`.pi/skills/drafting/SKILL.md` for drawings, dimensions, views and drafting icons;
`.pi/skills/interior-assets/SKILL.md` and `.pi/skills/interior-placement/SKILL.md` for interior
assets and contact-plane placement; `.pi/skills/enforce-architecture/SKILL.md` before changing crate
layers or dependencies. For workshop output and the order package read
`.pi/skills/workshop-output/SKILL.md`; for bug reproduction, logs and layer triage read
`.pi/skills/debugging-runbook/SKILL.md`; when choosing or adding tests, GUI evidence or GPU/CI gates
read `.pi/skills/test-strategy/SKILL.md`. Naming another program
— Blender included — states a quality bar, never a specification: decompose the borrowed behaviour
into the button, the modifier, the feedback, the cancel and the awkward case, decide them in our
words, and record an ADR when the decision is not reversible. A UI change is verified silently by
default (an `egui::Context` driven with `RawInput`); colour, contrast and translucency need an
offscreen render or a live run, and the task says which one was used.

### 1.4 Planning a future task without writing

A second terminal started as `pi --tools read,find,ls` is the planning instance: no `edit`, no
`write` and no `bash`, so it reads the plan, the map and the code through `rust-analyzer` and cannot
touch the tree. `/plan-task <idea>` there returns a duplicate check, a lead, Why, Shape, Done, the
`files:` hint and the ready `cargo xtask task add` command, plus the ADR question and the open
questions for the owner. The writing session files the entry — one writer per repository, because
`STATE:`, `plan/SESSION.md` and the work order hold exactly one live task.

### 1.5 Before the first edit: order the work by the cost of being wrong

The first step of any task is the one decision that, if it is wrong, throws away every line written
after it: the shape of a shared signature, a type, the end points of a new number, the host that
owns a surface. Verify that decision with the cheapest gate available **before** propagating it to
call sites, tests and docs. A change that spreads from one file to a signature, a dozen callers and
their tests is not started until the first link compiles. This is what prevents the cycle
"edit → the compiler or clippy says no → reshape → edit again".

- **A full signature is full.** A function that already takes seven arguments is at
  `clippy::too_many_arguments`: the eighth value enters a struct (`HandleSpec`, `Target`), not the
  parameter list. Decide the shape before touching a caller.
- **Write both end points of every new number first.** The minimum, the maximum, and what the
  gesture does at each. A minimum nobody can grab or see is a wrong minimum, not a user problem.
- **One `Done:` clause, one test.** Two clauses that share an assertion share a test; an existing
  harness is reused rather than copied; a clause that cannot be checked headlessly says so before
  its harness is written, not after.
- **Narrow gate before propagation.** After a structural decision, run
  `cargo clippy -p <crate> --all-targets` and that crate's tests, then update the callers. The same
  gate at the end is a confirmation, not the first look.
- **Task-scoped gate; full `ci` rarely.** In a stream and on a merge to `dev`, finish with the
  task-scoped `cargo xtask ci --changed` (affected packages and tests from the changed paths, plus
  the GPU step only when render/graphics paths changed), not the full workspace run. The full
  `cargo xtask ci` runs only before a merge to `main` or before a push, and manually or when
  root/global/foundation files change as needed — never on every merge to `dev` or every commit.
  After a green gate, a commit that touches only `plan/` needs `cargo xtask plan`, not another pass.

## 2. Non-negotiable constraints

- **Rust only.** No JS/TS, no scripting runtime, no code generation into other languages.
- **Native.** Windows, Linux and macOS from one codebase. No webview shells, no browser as the primary target.
- **Free and accessible.** Dependencies must be free and permissively licensed: MIT, Apache-2.0, BSD-2-Clause/3-Clause, ISC, Zlib, Unicode-3.0, MPL-2.0. GPL/AGPL or anything requiring an account, a paid tier or a foreign payment card is a stop-and-ask. Every new dependency needs one sentence of justification.
- **Pure Rust dependencies.** Z3L does not compile, vendor or ship C/C++/Objective-C code. A dependency that builds native code (`cc`, `cmake`, `bindgen`, or a `-sys` crate with bundled sources such as `lzma-sys`, `xz2` or `vtkio`) is forbidden. Bindings to libraries the operating system provides (X11, Wayland, Vulkan, Metal, fontconfig) are allowed only as platform integration, loaded through Rust FFI; they must not add native build steps to our build. `cargo xtask layers` rejects known C-vendoring crates. One exception is counted and proved instead of assumed: `openssl-sys` is the operating system's TLS on Linux, and the gate allows it while the resolved feature graph leaves its `vendored` feature off — the build that ships C (ADR 0189).
- **Graphics:** `wgpu` (cross-platform, pure Rust). **UI:** `egui`/`eframe`. Do not add a second GUI toolkit or a second GPU abstraction.
- **Performance is native, not "good enough for a demo".** Keep the frame path free of document scans and allocations; rebuild only what changed.
- **Language:** code, comments, docs, commit messages — English. Discussion with the owner — Russian.
  The wiki is the one artifact written for a person who is not reading the code — a developer learning
  the tree or a maker using the program — so it is written in the reader's language while its
  identifiers, paths and code samples stay English (ADR 0293).

## 3. Crate map and layering

```text
app                    L8  composition root: window, input, egui <-> wgpu, kernel adapter
crates/ui              L7  egui panels and viewport, dispatches commands
crates/mcp             L7  the editor as a tool server: the command registry projected into four MCP tools over stdio
crates/engine          L6  session, selection, view state, command registry, undo/redo
crates/render          L5  wgpu renderer
crates/final           L5  the final render: BVH, sampler, tracer, PNG
crates/scene           L4  renderer-agnostic frame description, camera, lights, grid
crates/export          L3  order package: one manifest and flat tables other programs read
crates/mesh            L3  evaluation cache: revision -> solid, triangle mesh and a panel's derived holes
crates/param           L2  document features -> kernel calls
crates/project         L2  scene file envelope: read, write, atomic save, preserved sections
crates/catalog         L2  nomenclature directory: item envelope, the registries a package carries, the validated snapshot
crates/materials       L2  the render's material base: records, the portable library file, decor pictures
crates/kernel-truck    L2  geometry kernel adapter implemented with truck
crates/kernel          L1  geometry kernel port: profiles, bodies, booleans, tessellation
crates/model           L1  document data: placements, panels, assemblies, hardware, materials
crates/units, geom     L0  lengths (micrometres), angles (millidegrees), vectors, frames, bounds, meshes
crates/testkit         dev-only test helpers (may depend on anything)
state-contract         tool  plan gate, report, writer and CLI; a project imports it, reusable
xtask                  the host's rules and the ci gate; no plan logic
```

- **Crate names are bare, and a module may not hide one.** The crate is `model`, not `z3l-model`; a
  publish, if it ever happens, is `package = "z3l-model"` in `Cargo.toml` and no `use` changes.
  `cargo xtask layers` fails when a crate declares `mod <name>;` for a crate it depends on, because
  `name::…` would then resolve to the module (ADR 0135, `plan/rename.md` §6).
- **Layering is enforced** by `cargo xtask layers`. A crate may depend only on crates in **lower** layers, and the same table lists per-crate forbidden dependencies. A new crate must be registered in `xtask/src/main.rs` and in `PROJECT.md` in the same change.
- `model` holds serializable data and its invariants only: no `wgpu`, no `egui`, no window, no file I/O, no geometry kernels.
- `kernel` is our port: `model` and `param` never see a third-party kernel type. `kernel-truck` is the only crate allowed to depend on `truck`; the app constructs it and injects it into the session.
- `engine` must not depend on `wgpu` or `egui`: that is what keeps "everything is a command" honest.
- `mcp` sits beside `ui` and the two do not depend on each other: it reaches the document only through
  `engine`, it is forbidden `egui`, `eframe` and `wgpu` the way `engine` is, and it is the only crate
  allowed to depend on `rmcp` and `tokio` (ADR 0186). No editor path awaits it.
- `render` must not depend on `egui`: the renderer is a library, the shell wires it into `egui_wgpu`. Symmetrically, `ui` must not depend on `wgpu`, and `testkit` is reachable only through `[dev-dependencies]`. `cargo xtask layers` enforces all three.
- `ui` never mutates the document directly: it dispatches commands and renders session state.
- `scene` is data about a frame (what to draw), `render` is the driver that draws it. The document stores placements; cameras and viewports belong to the session or the shell.
- **The renderer core and the material library stay independent of the application** (ADR 0351): `final`, `render`, `scene` and `materials` are meant to be lifted into a standalone renderer application or another program. No new dependency from them on `model`, `project`, `catalog`, `engine`, `ui`, `mcp` or `app`; renderer-facing types (camera, lights, environment, sky, IES, textures, surfaces, geometry) live in `scene` or `materials`, and document-to-frame conversion stays in the shell or a dedicated bridge crate. The existing `scene -> model` id leak and the material-to-surface mapping in `app` are debt to remove, never a licence to add another.

The assistant track (ADR 0028) adds `agent` at a new layer between `engine` and `ui`; `ui`, the shell and `testkit` move up one number in the same change. Do not create those crates or edit the layer map before the code lands.

Editing anything under `vendor/` follows `vendor/AGENTS.md`: the upstream source is not ours to change.

## 4. Golden rules

### 4.1 Everything is a command

Every user-visible change to the document is a command in `engine`: a stable string id, a label, parameters, an `enabled` check and a `run` that returns `Result`. The UI, and later a CLI/API, dispatch commands by id. Pure view state (camera, panel sizes, selection highlight) may live in the shell or the session, but anything that changes the document goes through a command — that is what makes undo/redo and future automation possible.

### 4.2 Data is data

The document is plain serializable data with stable ids. It does not know about the GPU, the UI, the undo stack or file formats. Rendering reads the document; it never owns it. If a value can be derived (a mesh, a bounding box, a parts list), derive it in a lower-layer function and cache it by revision instead of storing it in the model. The document stores placements and the node tree; cameras, viewports, grids, selection and per-node open state are view state, not document data.

### 4.3 Units are explicit

Physical sizes are `units::Length`: integer **micrometres**. No bare `f64`/`f32` millimetres, centimetres or "units" in `model`, `param`, `mesh` inputs or command parameters. Floating point exists only at the geometry and rendering boundary (`geom`, `kernel`, `kernel-truck`, `render`); `param` converts `Length` to kernel millimetres at that edge. Formatting for humans and parsing from text go through `units`.

Angles shown to the user are `units::Degrees`: integer **millidegrees**. A placement stores a unit quaternion as its only rotation; Euler angles are a presentation derived on read and never serialized. The inspector shows intrinsic XYZ Euler angles in degrees, and the rotate gizmo writes the quaternion directly (ADR 0024). Angle formatting and parsing go through `units`.

### 4.4 Never crash

A furniture project is the user's work; a crash must never be the answer to bad data.

- Non-test code never panics: no `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!`, `unimplemented!`. Return the crate's error type and propagate with `?`; use `ok_or(..)?`, `let .. else { return Err(..) }` and `unwrap_or*` where a fallback is truly correct.
- Input-derived numbers are hostile: use `get()` instead of `[i]`/`[a..b]` for indices that come from files, parameters or arithmetic on them; use `checked_*`/`saturating_*` for lengths and counts; guard division by zero and NaN/inf casts; cap allocations sized by input.
- Validate before allocating. A panel of 10 km or a 4-billion-facet mesh is a `Result::Err`, not an OOM.
- Bound recursion and nesting (group and assembly trees, future expressions) with depth limits or seen-sets.
- Every crate denies the panic lints at the crate root, and the workspace forbids `unsafe`. Do not add `unsafe` anywhere; if some platform API truly demands it, stop and ask the owner first.

### 4.5 No format assumptions

- **Before the first release the file format has no past** (ADR 0096). A schema bump changes the layout and deletes the old loader in the same change: no migration pass, no `serde` alias for an older field name, no golden file for an older schema. One golden file per current schema; a `schema_version` other than the current one is a readable error. The day `1.0` ships this clause flips — older files keep loading, a bump ships a migration, and a new ADR records the flip. Compatibility promises follow released users, not version numbers, so earmarked freedom must not be spent silently.
- `#[serde(default)]` marks a field that is optional in the *current* layout. A default that exists only so a previous layout can load leaves the tree with the migration — before `1.0`, it leaves now.
- Never assume a material, thickness, unit or hardware type exists: all of these are data with defaults chosen by the document, not constants in code.
- Unknown enum variants from a newer file are an error the user can read, never a panic or a silent reinterpretation.

### 4.6 Clean room

We may study other furniture CAD programs for **behaviour and look only**. Never copy their code, resources, file formats, UI text or assets; never decompile or extract data from them. Implement from public knowledge, published standards and observation. Third-party assets must be permissively licensed, keep their license file next to them, and get a row in `ATTRIBUTION.md` in the same change (create the file with the first asset). Do not add assets at all until a feature needs them.

One corpus is checked in and is not an asset: `k3Wiki/` holds the owner's own collection of K3-Mebel's public documentation, so that prior art needs no folder outside the checkout (ADR 0271). It is read for the domain's behaviour and cited in a note; no crate, test, data file, interface string or shipped artifact may read it, quote it or reuse its wording.

### 4.7 Tests are the gate

Every change comes with tests. Domain invariants, unit conversions, command behaviour and error paths are tested without a GPU or a window. A bug fix ships with a regression test that failed before the fix. UI changes are verified by looking at the result, not only by compiling.

### 4.8 Dependencies are a budget

Prefer the standard library and the crates we already have. A new crate must be justified, licensed permissively, maintained, and pinned in the workspace. No dependency may pull in a web runtime, a second GUI toolkit or a second async runtime.

Z3L is a Rust product: no dependency may compile or vendor C/C++/Objective-C sources, with the one counted exception of §2 (`openssl-sys` without `vendored`, ADR 0189). Check the build script and the feature graph before adding a crate; `*-sys` crates are a red flag unless they only bind an OS library. When a dependency forces a native feature we do not need, narrow its features or vendor a minimal patch with a note — do not accept the C build.

### 4.9 Do not invent the domain

`Panel`, `Assembly`, `Group`, `Hardware`, `Dimension` and `Material` are described in words in `PROJECT.md`. Their exact fields, coordinate conventions and invariants are designed in M1 (see "Open model questions" in `PROJECT.md`). Do not guess a schema while scaffolding, and do not extend it silently: propose the change, then implement it after approval.

### 4.10 Space and views

- The document stores model-space data: the node tree, placements (each node's origin), stored `pivot_local` offsets, geometry features, materials, and the camera and light **objects** the user authored, together with the active camera. The built-in camera and light are defaults, not nodes. The document never stores a viewport, a selection, a hover highlight, a node's open state or the navigation of a viewport camera.
- A `Placement` is a rigid transform relative to the parent frame. World transforms are composed from the root; scale and shear are not placements.
- A node's **origin** is the start of its local frame and is implicit in `Placement::translation`; the content's anchor becomes that origin once, at creation, and the rotation is kept (ADR 0082, ADR 0088). An open chain anchors at its first point, a closed ring at its bounds centre, a panel at its base corner (ADR 0083), a primitive at its own origin and a group at the centre of its children's union. The **pivot** is a separate `pivot_local` offset, zero at creation. A later edit, move or turn never recomputes an object's origin; a panel's outline edit or rectangle-to-contour conversion is the only re-anchor, and it compensates the translation so every world point stays put. `node.origin.rebase` re-anchors an origin while keeping the world vertices and `pivot_world`.
- A placement stores a unit quaternion. The inspector presents it as intrinsic XYZ Euler angles in degrees (ADR 0024); the rotate gizmo writes the quaternion directly. Both gizmos act at one stored `pivot_local` offset from the node's origin (`Project::pivot_local` / `pivot_world`): a panel keeps it at zero, a container is born at zero, a group puts the centre of its children's union into its translation (so its pivot offset is zero), and the root is always zero and not editable. The pivot is document data edited by `node.pivot.set` / `node.pivot.center`; it never follows a resize or a reparent (ADR 0026, ADR 0088). The rotate rings are world X/Y/Z aligned and do not turn with the node; a drag pre-multiplies the parent-frame turn onto the quaternion. A turn about a non-zero pivot also adjusts the translation so the pivot stays fixed; at a zero pivot the translation is untouched (ADR 0027). Move/Rotate mode is view state.
- View state — viewport navigation, projection, grid, shading, selection, hover, open containers — lives in the session or the shell (ADR 0029). Cameras and lights the user adds are scene objects with undo (ADR 0036). Named views are the only optional exception and are presentation metadata.
- A viewport is a UI adapter: it turns input into camera moves or commands and draws a scene. Picking returns document `Id`s, never mesh indices or pointers.
- A panel's local frame has its zero at the minimum corner; faces are `A` (at `z = thickness`) and `B` (at `z = 0`), vertices run counter-clockwise from the zero corner, and edge `i` joins vertex `i` to `i + 1`. Vertex and edge ids are stable and never reused; their numbers are labels, not keys. Machining is stored in panel-local coordinates; an edge reference is a topology reference, not a second coordinate system.
- Manipulation goes through a command; the UI never writes a placement directly.

### 4.11 The assistant is a client

Faber is the in-app assistant (ADR 0028). It is a client of the same surface as the UI, never a
second way into the document.

- Every assistant action is a command, a query or a session view operation. No private mutation path,
  no direct `Project` write, no shell or filesystem tool by default.
- The core (`agent`) has no network, no language-model SDK, no async runtime, no `egui`,
  no `wgpu`. The model is an injected adapter; a scripted model must run a whole task in tests.
- Disabled by default: no endpoint, no tools, no network call. Keys and conversations never enter the
  document, the repository or a log; the audit trail is a sidecar file.
- The assistant reads the scene as data — tree, panels, materials, placements, diagnostics, derived
  measures. A screenshot channel for a vision model needs its own decision.
- External systems (material catalogue, order registry) are reached through the API their own UI
  uses, never through their database. Irreversible external effects — ordering, issuing, sending —
  require explicit confirmation and an idempotency key.
- Any capability the assistant has must also be reachable from the UI or a CLI.

### 4.12 Icons are assets, not improvisation

Toolbar and service icons are authored SVG under `assets/icons/<theme>/<name>.svg`, embedded and
rasterised by `crates/ui` at the size they draw; they are not drawn in code and not fetched at
runtime.

- Read `assets/icons/STYLE_GUIDE.md` (what an icon must mean) and `assets/README.md` (what the file
  must contain) **only when adding, editing or reviewing an icon**. They are not session reading and
  do not constrain code that merely displays an icon. `assets/icons/AUDIT.md` holds the measured
  state of the set and the options that were rejected; read it when reconsidering the pipeline, not
  when drawing.
- The guide wins on meaning, the README wins on file format; when they disagree, fix the losing file
  in the same change.
- A new icon ships with its file, its row in the README theme table, the button that draws it and a
  test for the empty-file fallback. Renaming or moving an icon or theme is an API change and updates
  `crates/ui` in the same commit.
- An icon never replaces a label on a destructive or irreversible action, and never comes from
  another product without `ATTRIBUTION.md` (§4.6).

## 5. Stack

| Area | Choice |
|---|---|
| Language | Rust 2024 edition, MSRV 1.95 |
| UI | `egui` + `eframe` (native, `wgpu` backend) |
| Graphics | `wgpu` 30 (`egui-wgpu` 0.37 is pinned to the same major version) |
| Geometry kernel | `truck` (Apache-2.0), behind the `kernel` port; only `kernel-truck` may use it |
| Math | `glam`, re-exported through `geom` |
| Serialization | `serde` (+ `serde_json` until a binary format exists) |
| Assistant transport | `ureq` over the operating system's TLS, in `mcp` only (ADR 0189) |
| Errors | `thiserror` per crate |
| Logging | `log` (the shell installs the sink) |
| Tests | built-in test harness; `testkit` for fixtures |

`render` and `egui-wgpu` must agree on the `wgpu` major version, otherwise device/queue types do not match and the paint callback cannot be wired. Bump them together.

## 6. Before you finish a task

```sh
cargo xtask ci --changed
# Full gate only before merging to main or before pushing, or manually/foundation changes:
cargo xtask ci
```

In a stream or on a merge to `dev` the task-scoped `cargo xtask ci --changed` (alias
`cargo xtask check-changed`) is the gate: it diffs against the plan base or merge-base plus
untracked files, maps paths through `cargo metadata` to changed packages, reverse dependents and
meta gates, runs `fmt` always, clippy/tests for the affected closure, and prints selected and
skipped steps; `--dry-run` prints the selection without running commands. It falls back to full
coverage above about 60% of workspace packages affected, for foundation/global/unknown paths, or
when the base cannot resolve. GPU tests are paused by `GPU_TESTS_PAUSED = true` in
`xtask/src/main.rs` (ADR 0417): `ci` (full, changed, fallback, `--gpu`) and `cargo xtask test-gpu`
select and run no GPU suite and print `GPU tests: skipped (paused)`; every real GPU test stays
`#[ignore]`, and ordinary `cargo test` opens no GPU device. The heavy `cargo xtask ci` (full and
`--changed`, not `--dry-run`) takes the machine-wide `z3l-ci.lock` so worktrees serialize heavy
gates; fast package checks take no lock, and GPU test processes still take `z3l-gpu-test.lock`.
The full `cargo xtask ci` is for a merge to `main`, a push, or a manual/foundation/root/global
check — not for every merge to `dev` or every commit.

The full `cargo xtask ci` runs `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --lib --tests`,
`cargo test -p state-contract --doc`, `cargo xtask layers`, `cargo xtask ui-rules`,
`cargo xtask plan`, `cargo xtask docs`, `cargo xtask wiki`, `cargo xtask skills` and
`cargo xtask kb --check`, then the GPU step (skipped while `GPU_TESTS_PAUSED` is true), in that
order, stopping at the first failure. The test step builds no doctest target — a doctest target links a
crate's dependency graph to run one example, and 21 crates have none — so a crate that gains a Rust
doctest is added to the `doc` step in the same change. Run the steps individually while
iterating (see below); run `cargo fmt --all` to fix formatting, the gate only checks it.

`cargo xtask skills` reads `AGENTS.md`, `.pi/skills/**/*.md` and `.pi/prompts/*.md` and fails with a
sentence naming the file when a backticked path or a markdown link does not exist, when a
`cargo xtask <name>` is not a command of the tool, when a `SKILL.md` frontmatter `name` is not its
folder or its `description` is missing, empty or unquoted, when a skill is over 200 lines or a
reference over 150, and when `AGENTS.md` §1.3 stops naming one of the interface skills. A bare file
name, a
command id and a `<placeholder>` are prose, not a claim, and are not checked.

`cargo xtask ui-rules` reads every shipped file under `crates/ui/src` and `app/src`
with `syn`, not as text, and fails with the file and the line when a feature module builds a colour
literal — `Color32::from_rgb(…)` with literal channels, a named ink, a raw struct literal — outside
`crates/ui/src/theme.rs` (the icon role inks are the second owner, ADR 0090), or creates an `egui`
host (`Area`, `Window`, `Modal`, a panel, `Popup`) outside the module whose row in `HOST_OWNERS`
owns that surface. Test code is not read: a test may drive whatever host it needs. A new surface is
one row in that table, and it names the surface, so the table is the inventory rather than a waiver.

`cargo xtask plan` fails when the plan files, the notes, the reference files or the `base`
contradict each other, and it names the mismatch in a sentence you can act on: a phase legend line
the writer would not produce or an id whose prefix letter the legend does not declare (declared with
`cargo xtask task phase`, never by hand), a missing or duplicated `STATE:` line, a key nobody reads, a `state=` other than `idle` or `doing`, an `updated=`
that is not a `YYYY-MM-DD` calendar date or is earlier than the `base` commit's date, a `base` that
is not an ancestor of `HEAD`, and an `idle` plan whose `base` lags commits that touched anything but
`plan/` (`HEAD` is a legal `base` while the plan edit itself is still uncommitted); `state=doing`
without exactly one `[~]` task of the `app` stream in `## Now` and a `plan/SESSION.md` carrying
`task:`, `goal:`, `now:` and `run:`, and a declared stream working a task without its own
`plan/SESSION.<key>.md` or with two `[~]` entries of one stream; `state=idle` with a `[~]` task of
the `app` stream or a leftover session note; a `STATE: task=` that is done,
sits outside `## Now`, belongs to another stream, or is not the first unfinished `app` task there;
`task=-` while `## Now` still holds an unfinished task of the `app` stream; a `## Next` paragraph that
does not name the current task, or — when no task is
scheduled — does not open with `Nothing is scheduled`; a duplicated task id; a `[x]` task outside `## Done`, or a `## Done` entry that is
not `[x]`; a finished task without a commit hash that exists, or with an ADR citation
`docs/decisions/` does not hold; a task line without a `**bold**` id; a task without a `files:` hint,
or any hint — closed tasks included — naming a path that does not exist; a `plan/map.md` row naming a
path that does not exist; a debt tag the `Tags:` line does not declare; a `STATE:` line or a task
marker in `plan/debt.md` or `plan/questions.md`; a `README.md` carrying a status line or a milestone;
a note that is empty, over budget or named after no task; a `STATUS.md`, `SESSION.md` or note over its
line budget.

Then check by hand:

- [ ] Every question the task raised was asked before the first edit and answered in the note or
      `plan/questions.md`; nothing ambiguous was decided by the session (§8).
- [ ] New behaviour has tests; a fixed bug has a regression test.
- [ ] A new kind of object has its creation control in the interface, not only a command.
- [ ] No new `unwrap`/`expect`/panic path (tests in the same file may use them).
- [ ] No floating-point physical sizes outside the geometry/render boundary.
- [ ] No document mutation outside a command.
- [ ] Camera, selection and viewport state did not leak into the document.
- [ ] New crate, module or dependency is reflected in `PROJECT.md` and the layer map.
- [ ] New dependencies are pure Rust: no C/C++ sources, no `cc`/`cmake` build of native code, no C-vendoring `-sys` crate; `cargo xtask layers` passes the C-vendoring check.
- [ ] Public items have doc comments; a crate's `//!` comment still describes what it does.
- [ ] Keep the tree building at every step: a half-finished workspace blocks everyone.
- [ ] The plan is updated (see 6.1) and `cargo xtask plan` passes.
- [ ] A change a person using the program can see has its `CHANGELOG.md` line in the same commit, and
      a refactor, a test or a plan edit has none (§6.3).
- [ ] The completed operation is committed; that commit is a working checkpoint.

While iterating, run less: `cargo test -p <crate> --lib --tests` and `cargo clippy -p <crate> --all-targets`. The gate above is the final check.

### 6.1 Commit each completed operation

Commit after every coherent, fully verified unit of work — not at the end of a session and not only when the owner asks. A commit is the rollback point: checking out any such commit must produce a working result, not a half-finished step.

- A "completed operation" is a change that is self-contained and passes the gates above. If a task has independent steps, commit each step separately.
- Do not mix unrelated changes in one commit, and do not leave finished work uncommitted while starting the next operation.
- A scaffold that does not build or pass tests is not a completed operation; keep it with the first working step.
- Stage explicit paths and review `git diff --cached` before committing. Never use `git add -A` blindly.
- Commit messages and bodies are in English, in the project's Conventional Commits style.

The commit closes the operation; the plan files close it too, in the same change:

1. Mark the task `[x]` in `plan/BACKLOG.md` with the short hash of the commit that delivers it. When a
   task needs several commits, mark it on the last one. `cargo xtask task close <ID> --commit <hash>
   [--next <text>]` does this, rewrites `plan/STATUS.md` and deletes `plan/SESSION.md` in one gated
   write; the `## Next` paragraph is the tool's, so `--next` only supplies words a person wants (a
   close that leaves the order empty keeps the sentence the gate requires in front of them). The
   verbs cover every file of the plan (`task`, `state`, `file`), so a refusal is a bug to report, not
   a licence to edit `plan/` by hand.
2. Rewrite `plan/STATUS.md`: a new `STATE:` line (`task` = the next task, `updated` = today, `base` =
   the commit whose tree the plan describes — `HEAD` when the plan edit is its own commit, the parent
   when the edit rides in the commit it describes) and a new `Next` paragraph. Never append to it.
3. Delete the session note — `plan/SESSION.md`, or `plan/SESSION.<key>.md` for a declared stream,
   whose marker the close clears and whose `plan/STATUS.md` it leaves alone — and set `state=idle`.
4. Move a newly discovered gap to `plan/debt.md` and an owner decision to `plan/questions.md`. Neither
   file grows unless something new is found; do not re-copy entries that are already there.
5. If the feature moved (a new module, a rename), update its row in `plan/map.md`; if the feature is
   new, add a row. A stale row is a defect the reader fixes.

Starting a task is the mirror image: `cargo xtask task start <ID>` sets `[~]`, `state=doing` and
writes `plan/SESSION.md` from the entry in one validated step (a declared stream's own checkout writes
only its session note and leaves the shared plan alone, ADR 0285) — a declared stream's task writes
`plan/SESSION.<key>.md` and leaves `plan/STATUS.md` untouched, because one line has one writer; while `## Now` is empty it also takes
the head of `## Next` into the order, which is where the old `take` then `start` pair came from. A
task that arrives out of the work
order — an owner-directed interjection — is filed with `cargo xtask task add --at top`, which puts it
first in `## Now` and points `state` at it; without `--at top` a new entry lands at the end of `## Next`,
the section work is collected in before a stream takes it, so filing never disturbs the order a session
is working through, and `--section Bugs` files a defect; an entry filed under `## Bugs` or `## Next` joins the
order with `cargo xtask task take <ID> [--at top|end]`, which leaves `STATE:` alone when `## Now`
still has work and becomes the current task when it is empty; `cargo xtask task defer <ID>` moves an
open entry the other way, out of the order and back under `## Next`, and points `STATE:` at the next
head because the order always has one; `cargo xtask task unstart <ID>` ends a session and leaves the
open entry where it stood, which is how a task that turns out to wait on another one makes room for
its prerequisite in front of it; `cargo xtask task reopen <ID> --next <text>` and
`cargo xtask state next --task <ID>` move the current task and the `## Next` paragraph together, and
`cargo xtask state where` rewrites the prose that says what the tree is. Keep `now:`, `run:` and `resume:` current with `cargo xtask task step
--now <text> --resume <text>` and `cargo xtask task set` after every meaningful step and every green gate run — a session that dies
must not lose more than the current sub-step — and close the task with
`cargo xtask task close <ID> --commit <hash>`, which marks it `[x]`, records the hash, moves it to
`## Done`, points `STATE:` at the next task, writes the `## Next` paragraph and deletes
`plan/SESSION.md`. The research note under `plan/notes/` stays: it says what a session measured and
ruled out, and the next one reads it through `cargo xtask task <ID>`.

### 6.2 Branch workflow: six streams, six worktrees and the merge center

The tree is split into six streams, each in its own git worktree, so two sessions never edit the same
checkout — which is how a plan line and a source file were lost once. The primary checkout on `dev`
is the merge center: it is not one of the six, it holds `plan/`'s shared files and integrates what
the streams deliver (ADR 0359).

| Stream | Branch | Where it is checked out | Task letters |
|---|---|---|---|
| the merge center: `plan/`, integration, `CHANGELOG.md` | dev | the primary checkout, z3l | none |
| the application: shell, engine, render, the editor's own UI | stream/core | a sibling checkout, z3l-wt/core | A,B,C,D,E,F,G,H,K,M,N,P,R,S,T,U,V,W,X |
| MCP and the assistant | stream/agent | a sibling checkout, z3l-wt/agent | J |
| the materials catalogue and the workshop standards | stream/catalog | z3l-wt/catalog | O |
| the prototype mechanism | stream/prototypes | z3l-wt/prototypes | Q |
| the final render: the tracer, its BVH and the image it writes | stream/render | z3l-wt/render | Y |
| importing another program's formats: the Basis-Mebelshchik hardware sets, its scenes and the mounting information a fragment carries | stream/import | z3l-wt/import | I |

- `main` holds only verified, merge-ready work and moves forward only through a `--no-ff` merge of `dev`, so the merge point is explicit. Nothing is committed directly to `main`.
- A stream branches from `dev` and merges back into `dev` when its task is finished and the task-scoped `cargo xtask ci --changed` is green there; the full `cargo xtask ci` belongs to a merge into `main` or a push (or a manual/foundation check), not to every `dev` merge. It merges `dev` in often and never merges into another stream. A hot-fix follows the same path: fix, gate, merge.
- **The primary checkout collects.** The merge center on `dev` works no task: its letters belong to the `core` stream, its `STATE:` stays `state=idle task=-` and its `## Next` opens with `Nothing is scheduled`. It takes a task from `## Next` into `## Now` for the streams (`task take <ID>`), folds their close markers into the backlog after the merge, and indexes their ADR rows. A stream pulls `dev` in from its own worktree; the primary pulls a stream back, because git will not move a branch another worktree has checked out and only this checkout writes `plan/`. The integration session merges every finished stream before it takes the next task, and closes the entry with the merged hash. The `base` freshness rule is therefore judged here alone: a stream worktree's own commits leave its copy of `plan/` stale by design, so `cargo xtask status` and `cargo xtask plan` say which checkout the rule belongs to instead of refusing to print the state.
- The stream's letter is the phase of its tasks: `J`, `O`, `Q` and `Y` are declared by `cargo xtask task phase`, and the application stream keeps the area letters because the order may not be renumbered. A stream is declared in one place, the `STREAMS:` line of `plan/STATUS.md`, with the line's only writer: `cargo xtask state streams agent=J catalog=O prototypes=Q render=Y,L import=I core=A,B,C,D,E,F,G,H,K,M,N,P,R,S,T,U,V,W,X` (an undeclared checkout cannot mark its own task, because its letters still belong to `app`). A task runs in the checkout of its letter's stream.
- **`plan/` has one writer for its shared files: the primary checkout on `dev`.** Filing, `take`, `defer`, `state`, `phase` and the reference files (`map`, `debt`, `questions`, `CHANGELOG`) happen there and nowhere else, so six branches do not fight over one order. A stream commits code and never those files.
- **A stream's task's state lives in the two files it owns** (ADR 0285): `plan/SESSION.<key>.md` and `plan/notes/<ID>.md`. In its own checkout it runs `cargo xtask task start <ID>` (writes the session note and nothing else), `task step` and `task note` (keep the note true and record what was measured), and `cargo xtask task close <ID> --commit <hash>` (appends `<!-- z3l-closed <hash> <date> -->` to the note and deletes the session). None of them touches the shared plan, so a session begins and ends its task without waiting for the primary; the gate reads a declared stream's live task from its note and a closed one from the marker.
- **The primary folds a close in after the merge:** `cargo xtask task close <ID>` without `--commit` takes the hash the marker names, marks the entry `[x]`, moves it to `## Done` and takes the marker out of the note, so at rest the backlog is the one home of the state. A close the integration session annotates with the merged commit passes `--commit` and that hash wins.
- **A tool's root is the checkout the command runs in**, resolved at run time as the nearest directory above the working one that holds both `plan/STATUS.md` and `Cargo.toml`. A worktree and the primary may share a build directory; neither writes the other's plan.
- The lock file lives inside a checkout; what holds the one-writer rule across worktrees is the tool: in a checkout whose branch is a declared `stream/<key>` it refuses every plan write except the stream's own files, its own task's `start`/`close`/`unstart`, and the two notes it keeps (`task step`, `task note`), and says which checkout to run the verb in (P26, ADR 0285).
- A stream's live task is written down even before the primary knows about it: the stream's own `task start J1` writes its `plan/SESSION.<key>.md`, so several checkouts do not hide behind an idle state line (P17, ADR 0176), and the primary may still run `task start J1` itself, which writes the `[~]` marker beside the note it does not own. The note, not the marker, is what a declared stream's tree reads. The application stream runs its tasks in `z3l-wt/core` the same way, under its stream key `core` (ADR 0359).

### 6.3 The changelog is written with the change

`CHANGELOG.md` says what a person using Z3L notices, and the primary checkout writes it alone, by the
same one-writer rule as `plan/` (§6.2): a stream commits code, and the integration session adds the
line in the commit that closes the task after the merge.

- One line per thing that person can see: a feature, a behaviour that now differs, a defect fixed. A
  refactor, a test, a plan edit and a dependency nobody sees add no line — a changelog that lists
  everything is a second `git log`, and nobody reads one of those.
- The line says what the user can now do, and names the task and the decision when there is one
  (`Y10, ADR 0243`). It carries no module, no command id and no account of the session.
- A file-format change is its own line and names the files that stop opening: before `1.0` a schema
  bump deletes the old loader (ADR 0096), so that line is the only warning the user gets.
- The shape — `## Unreleased`, one dated section per release, the five groups — is the file's own
  preamble (ADR 0258). Write inside it; do not restructure it to fit one entry.

## 7. Anti-patterns

- Business logic inside an egui event handler; writing to the document without a command.
- Storing a camera, viewport, selection or hover highlight in the document.
- Picking that returns mesh indices or pointers instead of document `Id`s.
- Reaching around the geometry port: `truck` types in `model`, `param`, `engine` or `ui`.
- Scale or shear in a placement; placements are rigid.
- `f32`/`f64` millimetres travelling through the domain; unit conversions scattered across crates.
- Deriving meshes every frame, or storing render data in the document.
- `unwrap()` on file data, user input, GPU results or locks; "it cannot be None here" assumptions.
- A feature that creates a new kind of object with no creation control in the interface (an
  API-only create is not delivered).
- Adding Tauri, Electron, a web server, a JS runtime, a second GUI toolkit or a second GPU API.
- Adding a dependency that compiles or vendors C/C++/Objective-C code just to save some Rust work.
- Inventing document fields, file formats or CNC code "for later".
- Copying code, shaders or assets from proprietary CAD or from unrelated projects.
- Silent data loss on load/save (dropping unknown fields, ignoring malformed values).
- Prefixing shell commands with a `cd` to an absolute home path: the bash tool already starts in
  the checkout's working directory, and a guessed or remembered home path is an external-directory
  read the permission gate refuses.
- Adding a dependency to save ten lines of safe code.

## 8. Working with the owner

- **An unclear task is a question, not a guess.** This is a duty, not a preference: the session
  must ask, and a session that builds a reading of its own has failed the task even when the gate is
  green and the code is clean. When a task is ambiguous, when a fact it needs is missing, or when a
  sentence of it does not match what the tree does today, do not pick a reading and build it: say
  what is unclear, say what the code measures now, and offer the two or three plausible shapes with
  what each one changes and costs. Ask once, with the options and the default you would take, and
  leave the work untouched until the answer arrives — a guess costs the owner a whole rework and
  spends their time twice, and a defect that survives it is reported to them a second time. A task
  whose answer needs a decision outside the tree (a place, a gesture, a document field, a behaviour
  a maker expects) is the same case, not an invitation to improvise. "It seemed reasonable" is not
  an answer to "why did you do that": the question goes to the owner before the first edit, and the
  answer is written into the task's note.
- **Plan before build.** Any task larger than one file starts with a plan; the owner is the technical director and approves it.
- **Explain non-obvious decisions in one sentence** (why this crate, this representation, this boundary). Do not re-explain variables and functions.
- **Expertise leads; the owner can overrule.** When a brief contradicts what the domain, UI/UX or these
  rules say is right, name the conflict, ask one question and propose the correct shape before the
  tree is touched. Never silently execute a wrong request, and never silently override the owner.
- **Keep it simple and incremental**: the smallest thing that works, then the next step. No speculative abstractions.
- **Artifacts in English, discussion in Russian.**

## 9. Where things are tracked

- `PROJECT.md` — product, domain vocabulary, crate map, milestones, open model questions.
- `README.md` — the product and how to build it. Development status lives only in `plan/STATUS.md`; README must not repeat it. If they disagree, `STATUS.md` wins and README is wrong.
- `CHANGELOG.md` — what a person using the program notices, newest first, one line per change with
  the task and the decision it came from; the primary checkout writes it with the change (§6.3).
- `AGENTS.md` — this file: the rules.
- `BRIEF.md` — the owner's original brief; do not edit it to match the code.
- `ATTRIBUTION.md` — vendored and bundled third-party components, their licenses and modifications.
- `assets/icons/STYLE_GUIDE.md` — icon visual language; read only when drawing or editing an icon
  (`assets/README.md` holds the file format, `assets/icons/AUDIT.md` the measured state of the set).
- `docs/philosophy.md` — what the program believes: the thesis, the three laws (`Local`, `Literal`, `Lasting`) and the readings of the name. Read before a decision the rules do not cover.
- `docs/decisions/` — architecture decision records: one short file per decision, with the reason and the consequences.
- `docs/wiki/` — the two books, one for the developer and one for the user: one Markdown file per
  chapter with its place in the reading order in the frontmatter. `cargo xtask wiki check` is the gate,
  `wiki index` rewrites each book's table of contents, `wiki build` renders the HTML book into
  `target/wiki` (ADR 0293). Read `docs/wiki/README.md` before writing a chapter; read
  `plan/map.md` before deciding which chapter a feature belongs to.
- `docs/performance.md` — what a frame, an edit, a click and a megabyte cost: the probes and their
  numbers, the measured memory layout (why the tree carries no `#[repr(align)]` and pads only at the
  GPU boundary), and the ordered list of what to speed up next. Read it before optimising anything,
  and put a new number in it (and in `plan/debt.md` `[perf]`) when one lands.
- `docs/domain/classes.md` — the semantic class registry: encoding, traits and lifecycle; `docs/domain/products.md` — the product, its authored envelope and the workspace rules; `docs/domain/order-export.md` — the published order-package contract other programs read.
- `docs/domain/basis-file.md` — the Basis-Mebelshchik files: the container, the document types, the object kinds, the contours, panels, banding, machining and the mounting information, and what is still unknown. The evidence and the Russian account are in `docs/research/basis/` and `docs/research/fr3d/`.
- `docs/research/k3/` — the prior art kept as evidence: the project file's measured grammar and the
  nomenclature base's runbook, with the scripts that measured them. Never built, never shipped; the
  document says what may be taken from each.
- `docs/research/fr3d/` — the `.fr3d` research done under H2: «Импорт из Базис-Мебельщик», the
  reader/exporter and the sample's field tree; its grammar is folded into `docs/domain/basis-file.md`.
- `plan/STATUS.md` — the `STATE` line, where the project stands and what comes next; rewritten at the end of every task, never appended to.
- `plan/BACKLOG.md` — one entry per task with a stable id, its order, its labelled fields and a `files:` hint; the single list of what is done, in progress and next.
- `plan/notes/<ID>.md` — the research note of one task: what a session measured, decided and ruled out. Printed by `cargo xtask task <ID>`, read by nothing else, and kept after the task lands.
- `plan/SESSION.md` — the live task note; exists only while `state=doing`, template in `plan/SESSION.template.md`.
- `plan/map.md` — where each feature lives (feature → path + anchor); the dashboard prints it as `MAP`.
- `cargo xtask help` — every command with a one-line summary, generated from the command table. The plan is read with `task`/`status`, written with the `task` verbs and `state`, and `agents` prints the session contract below, versioned with the tool.
- `plan/debt.md` — accepted gaps, tagged by area; append-only, an entry leaves when the fix lands:
  `cargo xtask file` refuses a body that drops an entry the file holds, and `--replace` is the
  whole-file rewrite a person asks for when one has been paid off.
- `plan/rename.md` — the pre-release rename, which landed at `d4a56f3` (R1): what the old name
  touched, what the move cost, the four steps and the gotchas that outlived it. History, not a task
  to take; read it when a change adds a surface that carries the product name.
- `plan/refactor.md` — the design-rules refactor (task S7 and its subtasks): how to measure a module,
  the boundary, data, clean-code, documentation and test rules (`B`, `D`, `C`, `H`, `T` ids), the
  legibility test, what to borrow from a reference project, the audit procedure and the subtask
  template. Read when S7 starts; a subtask reads §3–§8. It leaves the plan with the last subtask.
- `plan/questions.md` — decisions waiting for the owner.
- `plan/archive/done.md` — the history the old status file carried; `git log --oneline` is the live record.
