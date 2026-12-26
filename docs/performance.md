# Performance

What this program costs per frame, per edit, per click and per megabyte, what has already been
measured and what has not, and where the next gain plausibly is. `AGENTS.md` §4.9 and §6 are the
rules; this page is the record, so a later session does not re-derive a number or re-litigate a
verdict that was already decided.

Two rules hold for everything here:

- **A claim about speed is a probe and a number**, never an argument. Every measurement below names
  the probe that produced it, and a probe lives in the crate whose cost it measures.
- **A change ships with its number.** An optimisation that cannot be measured in a headless run is
  not ready; the probes take the best of five runs so a busy machine reports its best case instead of
  nothing.

The measured numbers of the frame and the upload also live in `plan/debt.md` under `[perf]`, because
each of them is a gap that is still open. This page keeps the reasoning; that file keeps the debt.

## 1. What is measured today

Dev profile, headless, 2026-11-17, root spheres of 32 × 16 facets at 500 / 2 000 / 5 000 nodes.

| Cost | 500 | 2 000 | 5 000 | Probe |
|---|---|---|---|---|
| An edit anywhere (walk of the tree) | 0.42 ms | 3.6 ms | 18.4 ms | `an_edit_costs_the_walk_of_the_tree_and_not_the_vertices` |
| A rebuild that changes nothing | 0.41 ms | 3.67 ms | 18.4 ms | the same probe |
| A frame that changes nothing, in the window | 1.7 ms | 4.2 ms | 9.5 ms | measured in the shell |
| A click, empty space / through the field | 0.06 / 0.14 ms | 0.25 / 0.35 ms | 0.62 / 0.79 ms | `a_click_costs_the_objects_and_not_their_triangles` |
| One drawable's upload after an edit | 0.26 ms | 0.92 ms | — | `an_edit_uploads_one_drawable_and_not_the_scene` |
| Cold evaluation of the scene | 0.58 s | 2.2 s | 5.5 s | `an_edit_costs_the_walk_of_the_tree_and_not_the_vertices` |

The probes that assert a wall clock are `#[ignore]`d, because setting up a field of five thousand
spheres costs more than the rest of `cargo test` together, and a busy machine would fail a threshold
the machine is the cause of: `cargo test -p z3l --bin z3l -- --ignored` runs them and prints their
numbers, and `cargo xtask ci` does not (P32). The claim they guard is asserted without a clock beside
them, by the counter that makes a vertex-transforming walk fail on any machine.

The three numbers that matter for the interaction bar: a rebuild costs **3.7 µs per node**, a chrome
frame costs **1.9 µs per tree row**, and a click costs **the objects, not their triangles** (X59
turned 16 / 64 / 161 ms into 0.06 / 0.25 / 0.62 ms). Before X56 and X57 the same edit cost
27 / 109 / 285 ms and every edited frame 102 / 371 ms.

`SLOW_REBUILD` is 250 ms: a scene whose last rebuild overran it paints «Перестроение…», waits one
frame and runs the work on the next one, so the window answers input while a large scene builds
(`app/src/document.rs`).

### 1.1 An import

Release build, 2026-12-10, one run each; probe `an_import_costs_the_nodes_and_not_the_document`
(`app/src/document.rs`), which takes the owner's `72.k3` from `Z3L_K3` and otherwise from the
gitignored `local/k3/72.k3`; neither exists on a machine without the owner's files, and then the
probe stops after the fixture's part.

| Phase | `1.k3` (287 nodes) | `72.k3` (7 868 nodes) |
|---|---|---|
| read + plan | 43 ms | 442–497 ms |
| the commands | 93 ms | 13.4 s → 3.3 s → 0.57–0.65 s → **0.42–0.45 s** |
| the closing rebuild (meshing) | 45 ms | 1.7 s → 1.37 s → **1.15–1.17 s** |
| **read + plan + the commands** | **136 ms** | **0.89–0.95 s** |

The creation phase was 1.7 ms per node and followed the size of the *scene*, not of the file: every
command ran on a copy of the whole document, so an import is O(n²) and the copies were 10.0 s of the
13.4 s. An import is now one *planned* edit — the file is read, the plan is what will be created, and
the commands run on the document itself with one copy for the whole edit, which is the entry `undo`
restores (`Session::planned_edit_scope`, K18). The cost of a node no longer follows the scene: five
imports of the room into one document cost 93 → 101 ms where they cost 129 → 267 ms before.

What the commands cost, in the three measured rounds of 2026-12-10 with the same probe:

- **the fastening resolve per command — gone.** `InstanceResolve::resolve` keyed its stamp on the
document revision, which every command moves, so all 8 157 dispatches re-walked the document to
answer a question one command asks: 0.6 s. A command now declares that it reads the resolved
instances (`CommandSpec::reading_instances`), the session resolves for those and hands every other
one `None` (ADR 0276), and the import dispatches no such command. `catalogue.detach` is the one that
declares it.
- **the tree walk a command made — gone with the id → parent index** (§1.2). A `panel.create` no
longer follows the size of the scene.
- **the parameter payload was copied, and that was the last 0.2 s.** `72.k3` is 2 717 baked meshes
  and 5 151 groups, so `object.mesh.create` carries the mesh itself: 615 k vertices and 1.22 M
  triangles in the parameters of one command. `parse` cloned the whole `Value` tree before
  deserializing it — `serde_json::from_value(params.clone())` — which is a second copy of 5.5 M
  numbers per command. Deserializing from the borrowed `&Value` took the parse from **234 ms to
  41 ms** of the import, and it is a change no command's behaviour can see. What a mesh command
  still costs, in the same measurement: 27 ms copying positions and faces out of the plan, 115 ms in
  `serde_json::to_value` on the sending side, 41 ms to parse, 95 ms in `Mesh::new`'s own checks and
  37 ms to insert the node. A kitchen of boards alone would not pay any of it; a K3 project is meshes.

The import's own number — what a person waits for before the last rebuild starts — is the first
three rows: **0.89–0.95 s** on this machine, release build, three runs. The meshing is the frame's
work and not the import's, which is why the probe prints it apart and why the table has a fourth row
(the owner's reading of the clause, 2026-12-11, `plan/notes/K18.md`).

The closing rebuild is the frame's work, not the import's: it is the same evaluation every edit pays,
and the import only pays more of it at once. It is 1.15–1.17 s for these nodes, and the profile and
the candidate that remains are §4.1. Inside it, a three-point face stopped being ear-clipped: 1.2 M
faces of this kitchen are triangles already, and `object_mesh` now pushes their three points in the
order the face states them instead of projecting the face, checking that it was simple and picking an
ear to reach the same three vertices — 155 ms → 102 ms of the rebuild, measured before and after.

### 1.2 A selection of thousands

Release, 2026-12-10, best of five headless frames of the owner's `72.z3l` (19 MB, 7 868 nodes);
probe `a_frame_of_a_selected_kitchen_costs_the_selection_and_not_the_document`
(`app/src/frame_tests.rs`), which reads the scene into a session and drives `App::frame` with
`RawInput`. The file is the owner's, so the probe runs only when `Z3L_SCENE` names a scene or the
gitignored `local/scenes/72.z3l` is checked out.

| selection | before (2026-12-10) | now |
|---|---|---|
| nothing | 5.1 ms | 1.5 ms |
| 1 000 nodes | 13 ms | 2.3 ms |
| 3 000 nodes | 82 ms | 4.7 ms |
| 7 868 nodes (all) | 745 ms | 10.4 ms |
| the 272 nodes at the deepest level | — | 2.3 ms |

The before column was quadratic in the selection and linear in the document, because a document
lookup was a walk of the tree: `node`, `container`, `panel`, `parent_of` and `world_placement` each
scanned all 7 868 nodes, and the card, the gizmo, the ribbon, the tree and the drilling filter asked
per selected member. Where the 745 ms went, timed around the frame's surfaces: the viewport 390 ms,
the scene tree 165 ms and the ribbon 160 ms — the last one entirely `line_selected`, one
`Project::drilling` lookup per member. Inside the viewport, grooming the movable nodes cost 466 ms
across the three times that frame asked for it.

`Project` now keeps an id → parent index (`crates/model/src/tree.rs`, `Parents`), built with the tree
and kept by the four functions that change its shape (`attach`, `detach`, `index_hanging`,
`replace_contents`), skipped by the serializer and by `same_content`. A lookup is one hash per level
and one scan of the siblings — 45 at the widest container of this scene — and the path it walks lives
on the stack (`Chain`, 64 ids, the document's own depth limit), so no lookup allocates.
`Project::validate` rebuilds the index and compares it in a debug build, which is what makes a
command that forgot to declare a move a failing test rather than a slow frame.

The deepest level is measured apart because it is what a rubber band takes: a band of parts that
contains none of the others, so every member needs its own branch for a world placement and no
container above it is selected in its place. Those 272 nodes cost 2.3 ms a frame, because
`world_placement` — which used to scan the tree for the one node — composes the stored placements
down the chain.

What is left is the selection's own cost, now linear: grooming the movable nodes (3.2 ms of the
10.4, asked once a frame and shared by the interaction, the overlay and the drilling filter), the
tree's retaining of the selection and its rows (2.9 ms), the ribbon's `line_selected` (2.0 ms) and
the overlay's paint (1.3 ms). The index costs one `HashMap` entry per node — about 300 KB on this
scene — and it travels with an undo snapshot.

### 1.3 A drilling's picture

Dev profile, headless, 2026-12-12, the owner's own Basis kitchen (788 imported drilling lines, 1 251
nodes, 83 panels); the offscreen frame path of `app/src/ui_shots.rs` for the picture and
`a_kitchens_drilling_picture_costs_the_lines_and_not_a_frame` (`app/src/document.rs`) for the picture's
build. The file is the owner's, so the probe runs only when the gitignored
`local/basis/b3d/Моя кухня v3.b3d` is checked out; without it the probe prints a sentence and returns.

| | painted per frame | in the frame |
|---|---|---|
| a frame, no drilling picture | 1.4 ms | — |
| a frame, 788 lines painted in `egui` | **43.9 ms** | — |
| a frame now | **3.3 ms** | — |
| the picture's own build, per rebuild | **4.4 s** | **0.5 ms** |
| `egui` shapes of the picture, per frame | **31 444** | 0 |
| chains the frame carries | — | 5 516 (26 792 points, one draw call) |
| GPU, the whole window | 17.7 ms | 12.9 ms |

The defect was that the picture was screen-space paint: an axis and, per bore, two 32-point rings, a
translucent body and four walls, rebuilt on every rebuild by a per-line derivation that walked every
line for every panel. The frame now carries the axis and a wire cylinder per bore as chains of the
batched, depth-tested line pass (ADR 0290), so the cost of a picture follows the line count's
coordinates and not the frame's, and a bore inside a board is hidden by the board instead of being
painted over it.

### 1.4 A query over a million records

Release, headless, 2026-12-13, a generated directory of one million boards in eight folders, every
third filed and every tenth retired; probe
`a_query_over_a_million_records_costs_the_rows_it_answers` (`crates/catalog/src/catalogue.rs`), run
with `cargo test --release -p catalog --lib a_query_over_a_million_records -- --ignored --nocapture`.
The probe takes the best of five runs, as §5 asks; the record generation and the load are measured
beside the query so a slow machine is visible in its own column.

| cost | |
|---|---|
| generating the million records | 1 s |
| building the index in `Catalogue::new` | **3 s** (the validation of every record is most of it) |
| a query with no filter, by kind | **6 ms** |
| the same directory ordered by folder | **11 ms** |
| a text fragment matching one record | **67 ms** |
| the same directory ordered by the thickness column | **514 ms** |
| a headless frame of the window over a hundred thousand matches | **0.52 ms** |

The window used to build its list inside the frame: `catalogue.rs::tree` collected every record of
every kind into a fresh `Vec`, lowercased every name for the filter and sorted the result, every
frame, and the crate answered `items_of_kind` and nothing paged. The directory now builds two orders
once per revision — `(kind, name, id)` and `(folder, name, id)` — and each entry carries the record's
folded search text (its name, its slug and its foreign keys, lowercased once) shared by both orders
through an `Arc`. A query walks one index, tests the folded text in place and allocates only the id
list it answers, so a keystroke costs the shell's worker and a frame costs its rows (O26, ADR 0257).

The index costs 32 bytes per record per order before the text, and the text is one allocation per
record: at a million records the two orders are about 64 MB plus the folded names, on top of the
records themselves. What is left is the scan: 67 ms for a text fragment is a walk of every folded
name, which no index avoids while the counts per scope must be answered under the same filter. A
prefix index or a trigram table is the next decision if a supplier's million rows prove too slow on a
person's machine.

A column of the table is a third kind of order (O27): `Sort::Column` filters through the by-kind
index and sorts the answer, with the value of every match read once into one list — 514 ms for a
million matches, about 5 ms for ten thousand. That is a worker cost per keystroke rather than a frame
cost, and it is the price of holding no per-column order in memory; one order per column would cost
about 8 MB each at a million records and 56 MB for the seven the header offers.

A frame of the catalogue window is the viewport's cost and not the answer's: 0.52 ms over a hundred
thousand matches and 0.48 ms over ninety-nine, measured by
`a_frame_of_the_table_costs_the_viewport_and_not_the_answer` (`crates/ui/src/catalogue.rs`), which
drives the whole window with `RawInput`; the table draws the rows inside its height and the query
that filled the answer ran on the shell's worker (O27, ADR 0257).

### 1.5 A poll over a million records

Release, headless, 2026-12-15, a generated package of one million records, written directly as files
with its `index.json`; probe `a_poll_over_a_million_records_reads_one_index_file`
(`crates/catalog/src/source.rs`), run with
`cargo test --release -p catalog --lib a_poll_over_a_million_records -- --ignored --nocapture` and
`Z3L_RECORDS` sizing the package (default one million).

| cost | |
|---|---|
| a poll reading the package index (5 polls averaged) | **28 µs** |
| the same poll reading every record file stamp | **1.88 s** |
| loading the whole package (read, parse and validate) | **15.8 s** |

The watcher polls every 400 ms; before the package's own index existed each poll stat'ed one million
record files. The writer now writes `packages/<package>/index.json` last — the package version as its
stamp and one row per record (`id`, `kind`, `name`, `slug`, `folder`, `unit`, `archived`, and the
record's file name, in file-name order) — and `revision()` reads that one file per package instead of
its records. A package written by an older build has no index and is still stamped the old way, so it
opens unchanged; a snapshot always reads the records themselves, and an index row naming a missing
record file is a refusal naming both. A hand edit of a record file does not move the stamp of an
indexed package: the writer owns the index and rewrites it on every write.

### 1.6 One part of a kitchen dragged

Release, headless, 2026-12-15, the owner's `72.k3` saved as `local/scenes/72.z3l` (7 886 nodes);
probe `a_drag_of_one_part_in_the_imported_kitchen_holds_the_frame_budget`
(`app/src/frame_tests.rs`), which loads the scene, clicks a part, drags its X arrow and times each
`App::frame` with `RawInput`, best of five for the repeated frames. The file is the owner's, so the
probe runs only when `Z3L_SCENE` names a scene or the gitignored `local/scenes/72.z3l` is checked
out.

| cost (release) | |
|---|---|
| a still frame | **1.4 ms** |
| the click that selects one part, whole (pointer, press, release, frame) | **9.0 ms** |
| the selection frame itself | **2.8 ms** |
| the press on an arrow, whose distance fields probe the kitchen twice | **16.7 ms** |
| a drag frame (pointer moved one step) | **2.7 ms** best, 3.1 ms worst of eight |
| the drop, one `node.placement.set_many` and its rebuild | **13.2 ms** |

The gesture is inside the 16.7 ms budget already after K19's id → parent index took the quadratic
walk out of the selection, the gizmo and the tree: clicking a part is 9 ms against the 100 ms the
task asks, and a drag frame is 2.7 ms (best of eight steps), where the extra millisecond over a still
frame is the one copy of the `SceneFrame` the preview upload makes. `upload_scene` now copies the
frame once and applies the picks and the drag preview in place (K22), instead of copying the whole
scene twice per pointer move; the press is still the one shot that carries `measure_move`'s two
scans of the kitchen's surfaces and the drop the one guarded document copy plus the resting guard,
both paid once per gesture and not per pointer move.

### 1.7 Opening a large scene

Release, headless, 2026-12-16, the owner's `kitchen.z3l` (13 MB, 3 631 nodes), probe
`opening_a_large_scene_paints_first_and_keeps_the_window_drawing` (`app/src/frame_tests.rs`), which
drives the real `App::frame` with the disk reader and the opening worker; run with
`Z3L_SCENE=/path/kitchen.z3l cargo test --release -p app --bin z3l opening_a_large_scene -- --ignored --nocapture`.
Three runs:

| cost (release) | |
|---|---|
| the first frame that paints the opening state | **1.3 ms** |
| the whole open, until the tab lands | **701.8–707.3 ms** |

Before X156 the read, decode and first evaluation all ran inside `Document::open` before eframe
could paint a frame, so the window showed nothing for the whole wait. The open now runs on its own
worker: bytes arrive from `project::SceneFile::read_reporting` in 256 KiB chunks with a determinate
bar and a stage sentence (reading, decoding, preparing), cancellation is one flag checked at every
chunk and stage boundary, and the prepared scene returns without a GPU handle so the window finishes
and installs the tab on the frame it lands. The first painting frame is the second pass of the modal
surface — 1.3 ms after Open — against 0.7 s of work the worker does while the window keeps drawing.

### 1.8 Editing the imported kitchen

Release, headless, 2026-12-16, the owner's `kitchen.z3l` (13 MB, 3 631 nodes, 927 drawables), probes
`a_kitchen_parameter_scrub_evaluates_once_on_release_and_not_per_frame` and
`a_drag_of_one_part_in_the_imported_kitchen_holds_the_frame_budget` (`app/src/frame_tests.rs`),
`a_rebuild_reads_and_decodes_no_decor_it_already_holds` and
`a_kitchen_edit_uploads_changed_drawables_and_not_the_scene` (`app/src/scene_build.rs`), all run
with `Z3L_SCENE` naming the kitchen; the upload probe needs a GPU adapter.

The report was a freeze on moving an object, shifting a panel or changing a parameter. Measured
before the fix, one edit frame paid two full costs: `FrameMaterials::decor_of` asked the picture
source and decoded the PNG for every drawable on every rebuild even when `Decors` already held it,
and every document-bound scrub field committed with `CommitPolicy::Live`, so each pointer frame
dispatched a command and `Document::refresh` re-evaluated and re-uploaded the scene. Release
headless, one placement edit took 14.7–16.9 ms (evaluate 11.9–14.9 ms, drilling shapes 0.6–0.8 ms,
upload 0.25–0.46 ms) and the drag's drop frame 16.6 ms; in the debug daily build the same edit cost
20–23 ms.

After the fix: the decor picture is read and decoded once per library revision (the counting test
asserts one read across two evaluations), document-bound scrub fields — placement, panel length and
width and thickness, camera and light numbers, pivot and typed properties — use
`CommitPolicy::OnRelease`, and the evaluation cache still returns the same mesh `Arc` for every
unchanged node.

| kitchen cost (release, headless) | before | after |
|---|---|---|
| idle frame | 1.3 ms | 1.3 ms |
| a scrub's press / pointer-move frames | 15–17 ms per frame (live commit) | **2.9 / 1.4–1.6 ms** |
| the scrub's release frame and its one evaluation | — | **2.9 / 7.5 ms** |
| a panel drag frame (best–worst of eight) | 1.7–2.3 ms | **1.8–2.2 ms** |
| the drag's drop frame | 16.6 ms | **8.0 ms** |
| full scene refreshes per pointer frame | 1 (scrub) / 0 (drag preview) | **0 / 0** |

The scrub probe asserts the revision and the refresh counter do not move during the eight pointer
steps, that release is one command and one revision, and that the first frame afterwards evaluates
once. The drag probe asserts no revision and no refresh during the eight drag frames, one refresh on
the release, one revision and one undo entry that restores the placement.

Upload probe on the real adapter: 927 drawables cold-upload in 61.8 ms, an unchanged frame in
0.50 ms, one panel placement edit in 1.05 ms (it rebuilds that panel's face and edge slots and keeps
the other 926), and a preview moving the 64 drawables of the 635-node group `1250` in 4.77 ms.
`an_edit_uploads_one_drawable_and_not_the_scene` in `scene_build` proves the same ratio on the
sphere field; the renderer's `SlotCache` keys unchanged buffers by mesh, transform and colour
(X57), and a group preview rebuilds only the drawables whose transforms changed.

### 1.9 A live render

Y43 measured the Render place's live Camera mode on the demonstration scene in the development
profile, best of the probe `interactive_and_first_render_timings_meet_the_budget`
(`app/src/render_place.rs`; run with `-- --ignored --nocapture`). The first render is 880 × 600 at
8 samples unless stated; the numbers are the host-side budget the UI sees, not a print benchmark.

| Cost | Before Y43 | After Y43 | Budget |
|---|---|---|---|
| Interactive draft latency per camera move | 150–260 ms | 27–55 ms | ≤ 100 ms |
| First full render's first picture (one sample) | 1.6–2.3 s | 45–55 ms | ≤ 150 ms |
| Preview after moving during a running 64-sample render | cancelled only after 0.5–1 s host filter | 48–141 ms | ≤ 250 ms |
| Worst headless UI frame during a draft or full run | — | 0.4–0.5 ms | ≤ 33 ms |

The old draft paid the split direct/indirect à-trous filter on the host for every pointer move
(the GPU trace was a minor part); the new draft is 480 pixels at 4 raw samples and the raw run
skips the host filter (`final::job::run` passes zero levels when Denoise is off). `Tracer::new`
plus the driver's first dispatch costs about 1.5–1.7 s when cold, so the document opens a
background warm thread that also traces one 16 × 16 sample of an empty frame; the worker joins it
and the first real picture arrives with the settled pipeline. `Checkpoints` publishes sample 1 at
once. The full redraw waits `FULL_REDRAW_DELAY = 1000 ms` after the hand settles, and the host
filter checks the cancel flag per row and between à-trous levels so a new gesture stops a running
render at the next row instead of the end of the picture. `Document::render_frame` returns a cached
`Arc<SceneFrame>` keyed by the document state, and the HDRI map is decoded only when its path or
setting moves.

Y54 fixed the intermediate checkpoint path (the device reduce read `GpuPixel` at a four-`vec4` pitch
instead of eleven, which produced the repeated dot/stripe garbage during camera moves) and shortened
the settle debounce from 1000 ms to `FULL_REDRAW_DELAY = 300 ms`; the draft now stays visible until
the full run's first clean checkpoint replaces it. Y57 removed Y54's per-event draft cancellation,
which starved continuous gestures: a camera move now coalesces into one `draft_pending` flag while
the running draft publishes its checkpoints, the next draft starts from the latest camera when the
worker returns the tracer, `poll` repaints immediately when a draft is due and at 16 ms while
drafting, and the wheel uses the same zoom plus 300 ms settle path. Measured in Y57 on the fixture,
a continuous orbit-and-wheel burst started 3 drafts and painted 7 preview updates in 15.8 ms while
the camera kept moving, with no cancelled draft and no queued job. The Y43 probe re-run after Y57
(dev profile, 880 × 600 demo scene) measured warm 1701 ms, first full-render picture 61 ms, full
render done 600 ms, interactive draft 40 ms, preview after moving during a 64-sample full render
15 ms, and worst headless UI frame 0.4 ms during a draft / 4.1 ms during a full render; all Y43
budgets hold and the ignored probe prints the per-step numbers.


### 1.10 The final render's GPU tests (Y56, opt-in since I12)

`crates/final/src/device_tests.rs` has two sets: fast correctness tests (small frames and short
sample counts) and heavy probes (reference benches, converged 512/4096-sample checks, photon maps,
reservoirs, spectral probes). Since I12 **every test that creates a wgpu device or draws a GPU
frame carries `#[ignore]`**, in `final`, `render` and the shell (`preview`, `render_place`,
`material_preview`, `document`, `cli::{material,viewport,render}`, `ui_shots`). Ordinary
`cargo test` and the CPU steps of `cargo xtask ci` open no GPU device; CPU/parser/BVH/geometry
tests remain ordinary. The WGSL parser test in `device_tests.rs` needs no device and stays in the
ordinary test step. Run the opt-in GPU suites explicitly:

```sh
# the dedicated GPU suites selected by xtask (final, render, app)
cargo xtask test-gpu
# one crate's opt-in tests (add --nocapture for the printed measurements)
cargo test -p final --lib -- --ignored --nocapture
# one named opt-in test
cargo test -p final --lib <test_name> -- --ignored --nocapture
```

`cargo xtask ci --changed` and `cargo xtask ci` add the GPU step only when render/graphics paths
changed (or `--gpu` is passed), print `GPU tests: skipped (no render/graphics changes)` or
`GPU tests: running (final, app) — render/graphics paths changed`, and take the test-process GPU
lock per suite. The fast correctness tier is no longer part of the ordinary gate:

Measured 2026-12-22 in the dev profile on this machine: the fast run finished 213 tests with 27
ignored in 13 s at `--test-threads=8`; the heavy opt-in run finished 27 tests in 24 s at
`--test-threads=4`. Y62 supersedes that parallel timing: the GPU tests in `final::device_tests`
(and the ignored pixel tests of `render`) now share one cached device/queue per test binary and
hold a process-wide test mutex for their lifetime, so the fast tier runs its GPU tests one at a time
and finished 213 tests with 27 ignored in 54.6 s at the default `--test-threads` on the same
machine. The ordinary non-GPU tests stay parallel; the two full `cargo xtask ci` runs after Y62 took
2 m 37 s and passed without `RUST_TEST_THREADS=1` (the previous parallel run crashed with SIGSEGV in
`final::device_tests` and once hung a GPU process).

**Fast tier (50, run by the GPU step):** `the_integrator_parses_as_wgsl_before_any_device_sees_it`,
`a_checkpoint_shows_the_whole_frame_and_the_last_picture_is_the_written_file`,
`a_hidden_shell_passes_camera_rays_and_still_casts_its_shadow`,
`a_render_twice_at_one_revision_builds_one_tree`,
`instanced_array_members_render_the_same_pixels_as_expanded_members`,
`a_pixel_is_lit_where_the_viewport_projects_the_panel_it_sees`,
`the_entry_point_hands_back_the_image_and_the_save_writes_it`,
`a_cancelled_render_writes_nothing_and_leaves_the_old_file`,
`the_entry_point_names_itself_and_a_mismatched_counter_is_a_sentence`,
`the_pixel_scramble_is_constant_across_its_samples`,
`the_shader_reads_its_bounce_limit_and_sample_clamp_from_the_uniform`,
`a_bounce_limit_changes_the_picture_and_a_clamp_bounds_every_sample`,
`a_white_sphere_in_a_white_room_disappears`, `a_boards_grain_reaches_the_filtered_picture`,
`a_decor_shows_the_board_and_a_turn_runs_its_grain_the_other_way`,
`a_pane_displaces_the_floor_it_covers_by_the_angle_it_refracts`,
`a_pane_darkens_what_is_behind_it_by_the_tint_and_the_path_it_travels_inside`,
`the_radiance_clamp_is_out_of_reach_and_measurably_biased_when_it_is_not`,
`the_studio_is_the_render_settings_and_not_the_frames`,
`global_light_is_the_builtin_key_and_the_studio_and_never_an_authored_sun`,
`a_converged_pixel_stops_at_the_floor_and_the_picture_is_still_the_room`,
`a_no_retire_render_traces_every_pixel_to_the_full_requested_count`,
`a_sun_and_an_area_light_each_cast_their_own_shadow_beside_the_other`,
`a_window_is_transparent_when_the_camera_stands_behind_it`,
`a_scene_without_a_portal_renders_the_same_bytes`,
`a_render_through_a_pinhole_is_the_render_it_always_was`,
`an_emitting_surface_adds_its_own_radiance_to_the_picture`,
`a_normal_map_tilts_the_shading_normal_toward_the_light`,
`a_texture_direction_turns_a_decor_in_the_traced_picture`,
`a_directional_light_narrows_its_beam_and_keeps_its_power`,
`a_two_sided_light_emits_from_the_back_of_its_face`,
`an_emission_mask_scales_the_emission_white_lets_it_and_black_hides_it`,
`a_near_fade_removes_the_close_hot_spot_and_keeps_the_far_falloff`,
`a_closed_emitting_sphere_emits_outward_in_every_direction_single_sided`,
`a_picture_is_srgb_colour_in_a_decor_slot_and_linear_data_in_a_normal_map_slot`,
`the_learned_pass_on_the_device_matches_the_host_forward`,
`the_learned_denoiser_leaves_every_stripe_edge_column_where_the_wavelet_filter_leaves_it`,
`a_tile_past_the_cap_is_a_named_refusal_on_the_device`,
`a_time_budget_stops_the_run_on_the_samples_it_has`,
`an_hdri_environment_lights_the_plate_and_samples_bright_texels_with_bounded_variance`,
`a_physical_sky_lights_the_plate_and_matches_its_analytic_irradiance`,
`an_ies_profile_matches_its_analytic_intensity_and_the_uniform_profile_is_the_bare_lamp`,
`a_render_without_an_environment_map_or_sky_is_the_old_picture_byte_for_byte`,
`a_light_mix_refuses_its_caps_and_incompatible_settings_by_name`,
`subsurface_scattering_matches_the_bounded_diffusion_furnace`,
`an_anisotropic_metal_stretches_its_highlight_along_the_decor_direction`,
`a_grazing_shadow_ray_does_not_leak_through_a_bumped_panel`,
`the_secondary_ray_offset_is_the_floor_scaled_and_clamped_below_a_thirtysecond`,
`metrics_refuse_a_mismatched_or_empty_pair_and_report_infinite_psnr_for_exact_pictures`,
`the_aov_channels_read_back_within_rounding_and_zero_levels_is_the_raw_samples`.

**Heavy tier (27, opt-in):** `intermediate_checkpoints_are_the_scene_across_bands_and_downscaled_blocks`,
`a_lacquered_sphere_sheens_where_the_matte_one_turns_away`,
`a_two_hundred_sample_image_agrees_with_a_converged_reference`,
`a_shadow_ray_crosses_a_pane_with_fresnel_and_beer_lambert`,
`a_frosted_pane_spreads_the_bar_behind_it_and_the_clear_one_does_not`,
`a_hundred_and_twenty_eight_samples_stay_close_to_a_converged_reference`,
`at_four_thousand_samples_the_filter_moves_the_picture_by_under_a_code_value`,
`a_window_lights_the_plate_under_it_by_the_irradiance_a_rectangle_gives`,
`a_portal_cleans_a_window_behind_its_opening_and_keeps_the_mean_brightness`,
`a_wide_aperture_blurs_a_point_by_the_thin_lens_circle`,
`a_shallow_focus_reaches_the_reference_noise_level_at_its_own_sample_count`,
`the_learned_denoiser_beats_the_wavelet_filter_on_the_board_fixture`,
`the_split_filter_beats_the_single_wavelet_at_one_accumulation_on_the_board_fixture`,
`a_photon_map_cleans_the_glass_caustic_at_thirty_two_samples`,
`a_photon_map_that_is_off_is_the_same_picture_and_its_settings_do_not_leak`,
`a_normal_aware_photon_kernel_keeps_a_floor_and_a_wall_apart`,
`a_photon_map_emits_from_emitting_faces_and_an_hdr_environment`,
`a_light_mix_recombines_a_switched_light_without_tracing_and_keeps_the_all_on_picture`,
`a_reservoir_cleans_many_lights_and_a_partly_hidden_window_at_thirty_two_samples`,
`a_reservoir_that_is_off_is_the_same_picture_and_its_light_count_is_refused_by_name`,
`dispersion_spreads_a_bright_edge_into_an_ordered_spectrum`,
`spectral_mode_agrees_with_rgb_on_a_neutral_fixture_within_stated_tolerance`,
`spectral_dispersion_produces_ordered_fringes_that_without_dispersion_or_in_rgb_do_not`,
`a_bumped_panel_at_16_mm_shows_no_leak_or_dot_against_the_no_bump_render`,
`the_reference_bench_prints_per_fixture_error_and_passes_its_thresholds`,
`the_reference_bench_responds_to_denoise_off_one_light_off_and_the_photon_map`, and
`refresh_bench_reference_images` (writes the stored references only when `Z3L_BENCH_REFRESH=1` is
set: `Z3L_BENCH_REFRESH=1 cargo test -p final --lib refresh_bench_reference_images -- --ignored --nocapture`).

### 1.11 Limiting GPU load during a render (Y63, removed by Y64)

Y63 added an Advanced *GPU load* control (10–100%, default 75%) and a duty-cycle pause between
samples in `crates/final/src/gpu/mod.rs`. On the owner's running instance this only slowed every
render: one heavy sample still held the GPU at 100% for 2–4 s, with a 1–1.5 s pause only between
the peaks, while the average GPU load stayed far below 75%. The owner's decision for Y64 was to
remove the pauses completely — “убирай паузы между рендерами” — and Y64 does so: no `duty_pause`,
`sleep_unless_cancelled` or other sleep remains on the render path. The legacy `gpu_load_limit`
field stays in final render settings/metadata for compatibility, defaults to 100 and never slows a
run; Y68 later replaced the inert workspace `render_gpu_load` value with explicit preview
performance modes (see §1.17).

### 1.12 Continuous full-speed rendering, idle repaint and live-pane settles (Y64)

`crates/final/src/gpu/mod.rs::Tracer::trace` is the continuous loop again: every sample writes its
band uniforms, submits one compute pass over the bands, waits for that sample once, advances
progress, publishes checkpoints when due and starts the next sample immediately. No artificial
delay, batching or duty-cycle sleep exists in the render path. 100% is the default
(`DEFAULT_GPU_LOAD_PERCENT = 100`); the Advanced *GPU load* row and its messages were removed, while
an older metadata record carrying a lower value still loads and has no effect on speed; the old
workspace key is ignored and Y68 replaced it with the explicit Performance mode.

The shell no longer treats a running render as a reason to repaint at full frame rate:
`Document::poll_render_panes` and the shell's `animating` loop do not return `is_running()` as a
change. `RenderPlace::poll` wakes progress at 100 ms (10 Hz; final previews still arrive on the
snapshot notifications, 2–5 Hz by `SNAPSHOT_INTERVAL`) and drafts at 80 ms (~12.5 Hz); the Render
page's active progress timer is 100 ms. Test coverage:
`app::frame_tests::a_running_background_render_asks_for_a_timer_not_a_full_rate_repaint` proves a
job frame has no `app/src/main.rs` repaint cause and does have the render poll timer;
`app::render_place::tests::a_running_render_polls_at_the_progress_and_draft_cadence_not_full_rate`
proves the 100 ms / 80 ms timers and that no immediate (zero-delay) repaint is requested;
`app::document::tests::a_running_render_pane_is_not_a_change_that_asks_for_a_full_rate_repaint`
proves a running pane returns false from `poll_render_panes` when no new snapshot or answer landed.

A live render pane is created by `RenderPlace::live_pane()`: opening it starts the cheap camera
draft (480 px, 4 raw samples), not a heavy full render; camera moves coalesce through
`request_draft`/`draft_pending`, cancel any explicit full run and schedule only the light draft;
`settle_camera`/`settle_zoom`/`schedule` never schedule a heavy full redraw in a pane — the pane's
Render button is the explicit full-render action. The result is tied to the frozen scene/camera
snapshot through `RenderInputs`, and a changed document marks both the full Render place and the
live pane *Out of date* (`RenderPictureOlder` note/badge; test
`a_live_render_pane_marks_its_frozen_picture_out_of_date_when_the_scene_moves`). The live-pane tests
`a_live_pane_keeps_a_light_draft_and_never_schedules_a_settled_full_run` and
`a_live_pane_first_preview_uses_the_draft_path_and_marks_the_pane_started` cover the cancelled
worker, repeated settles and one-shot first preview. Y54–Y62 fixes (checkpoint reduce pitch,
preview retention, coalescing, zoom/FOV, out-of-date, camera aspect, serialized GPU tests) remain.

Probes and measurements (dev profile, RTX 5060 Ti, 2026-12-22):

- `final::device_tests::a_legacy_gpu_load_value_never_pauses_and_keeps_the_picture_identical`:
  96 × 72 × 32 on one warmed tracer, 100% vs legacy 10%: **21.85 ms vs 22.00 ms** (identical within
  noise), raw and finished pictures byte-identical; a cancel at a sample boundary returns promptly
  with the completed samples.
- `final::gpu::tests::the_sample_loop_has_no_pause_and_runs_every_sample_back_to_back` checks the
  loop source contains no `duty_pause`, `sleep_unless_cancelled`, thread sleep or batch planner and
  keeps the one-submit-per-sample shape. `final::job::tests::a_gpu_load_limit_is_bounded_and_defaults_to_100_percent`
  and the metadata/workspace compatibility tests keep old values loadable while defaulting to 100.
- `app::render_place::tests::interactive_and_first_render_timings_meet_the_budget` after Y64: warm
  1718.7 ms, first 880 × 600 render picture **48.9 ms**, finished **504.1 ms**, interactive draft
  **35.2 ms**, preview after moving during a 64-sample render **15.6 ms**, worst headless UI frame
  **0.5 ms** during a draft / **0.4 ms** during a full render (all Y43 budgets hold; UI frame well
  below the 33 ms target).
- Owner's `kitchen-photo.z3l` through the debug CLI (1568 × 863, 4 samples, `--no-denoise`), now
  with the pause and row-batching code gone: **53.9 s for all 4 samples** (13.5 s each including
  debug host scene/accumulation work), GPU utilization averaged **31.4%** over the wall time because
  GPU tracing alternates with host work; the same previous Y64+pause build had reached only sample
  2 of 4 at a 120 s timeout (with the duty pause and per-row fences). No artificial delay remains;
  the remaining multi-second single-sample GPU dispatch is the Y65 Adaptive GPU Batch Scheduler's
  target, not a Y64 pause.

## 2. Memory layout and alignment

### 2.1 The four mechanisms, and what each is good for

1. **A guaranteed layout on a device boundary** — `#[repr(C)]` plus `bytemuck`. This is correctness,
   not speed: without a predictable field order the WGSL offsets and `cast_slice` are guesses.
2. **Alignment of a hot struct to a cache line or a vector width** — `#[repr(align(32|64))]`. It pays
   only when the struct is read **alone** in a hot loop (a BVH node) or written by **different cores**
   (a shared counter).
3. **Padding inside a struct** — the holes a field order leaves.
4. **Alignment for SIMD** — meaningless while there is no explicit SIMD.

### 2.2 What the tree does today

`#[repr(C)]` appears in exactly eight types, all at the GPU boundary: `GpuFace`, `GpuNode`,
`GpuDecor`, `Uniform` (`crates/final/src/gpu/layout.rs`), `RenderCamera`, `MeshVertex`, `FaceVertex`
(`crates/render/src/geometry.rs`, `crates/render/src/lib.rs`) and `ShadowUniform`. The final render's
layout keeps the invariant that every member is `vec4`-shaped, so the WGSL declarations name the same
offsets without a `@align` anywhere. `bytemuck::try_cast_slice` guards the read-back instead of
assuming the mapped range is aligned.

There is **no `#[repr(align)]` in the tree**, and that is correct: every domain type is `repr(Rust)`,
which sorts fields by alignment and leaves at most a few bytes of padding, while `#[repr(C)]` on a
domain type would *add* padding, and an `align` attribute would grow every element of a `Vec`.

Measured with `size_of` on the shipped crates, 2026-11-24:

| Type | Size | Align | Padding |
|---|---|---|---|
| `units::Length` | 8 | 8 | 0 |
| `model::Placement` | 56 | 8 | 0 |
| `model::Panel` | 400 | 8 | ≤ 4 |
| `model::Node` (enum, largest variant `Panel`) | 400 | 8 | ≤ 7 |
| `model::Container` | 280 | 8 | ≤ 7 |
| `model::CameraNode` | 152 | 8 | — |
| `model::Project` | 360 | 8 | — |
| `scene::Drawable` | 664 | 8 | 0 |
| `scene::SceneFrame` | 720 | 8 | — |
| `geom::Aabb` | 48 | 8 | 0 |
| `geom::MeshData` (three `Vec`s) | 72 | 8 | 0 |
| `final::ray::Triangle` / `Hit` | 72 / 48 | 8 | 0 |
| `final::soup::Face` | 384 | 8 | 0 |
| `final::bvh::Node` | 72 | 8 | **7** |
| `render::MeshVertex` / `FaceVertex` | 40 / 48 | 4 | 0 |
| `final::gpu::layout::GpuNode` | 48 | 4 | 0 |
| `final::gpu::layout::GpuFace` | 336 | 4 | 0 |

### 2.3 Verdicts

- **Where alignment is already right:** the GPU boundary. It is hand-padded, `repr(C)`, and the
  padding is named in the comments rather than left to a reader counting bytes.
- **Where it would be wrong:** everywhere on the CPU side of the document and the geometry port. The
  document's cost is heap (`Vec`, `Arc`, `String`) and copy volume, not padding; `Panel` and `Node`
  carry a handful of bytes of slack each and no arrangement of attributes removes them.
- **Where it is a myth here:** false sharing. Nothing in the tree writes a hot value from two cores —
  there is no thread pool and no `rayon`; the tracer's `Progress` atomics are written by the tracing
  thread alone and read by the window once per sample.
- **The one place worth measuring:** `GpuNode` is 48 bytes, so a node begins on a 48-byte boundary and
  nearly always straddles two memory sectors of the traversal. Padding it to 64 (one full fetch per
  node) is a plausible trade — +33 % node memory (about 2 M nodes and +32 MB at the million-triangle
  cap) against fewer transactions per step of a loop that runs `pixels × samples` times. It is a
  hypothesis until `z3l render` shows a number; nobody should pad it on taste.
- **The second place, worth less:** `bvh::Node` carries 7 bytes of padding and could be exactly 64
  bytes with `u32` indices. But `Bvh::intersect` runs in tests only — the shipped traversal is in the
  shader — so the gain today is zero. Do it when a CPU tracer returns, not before.

## 3. How the rest of the code stands

**Evaluation and meshing — good, incremental, measured.** A mesh is keyed by the revision and the
features it was derived from, and a cache hit copies `Arc`s (`NodeGeometry` holds no vertex data). A
rebuild that changes nothing is the walk alone. Cold evaluation is 1.1 ms per 32 × 16 sphere and is
dominated by the kernel, which is the domain's cost, not a defect: the only real lever is not doing it
(more cache hits), and the cache already keys holes separately from the tessellation so a moved hinge
costs a clip and no meshing.

**Upload — good per drawable, weak per transform.** X57 keys a buffer by mesh, transform and colour,
so an edit uploads one drawable (0.26 / 0.92 ms). The remaining defect is that the world transform is
baked into the vertices: moving a body re-uploads its geometry. One buffer per unique mesh plus a
per-drawable transform in a storage buffer is the fix, and it is filed as `[perf]` debt.

**Picking — good.** A drawable is rejected by the box its mesh cache measured and cast only when the
ray reaches it; the cost is a small multiple of the object count rather than of the triangles. The
test asserts a 20 ms ceiling at 5 000 objects and measures 0.6–0.8 ms.

**The snap resolver — one walk of a baked body's triangles per frame.** A baked mesh answers the
places its own triangles describe, derived once per asset and shared by every node that carries it,
so a hinge in twenty doors costs one derivation and no vertex read per frame (U130). A body past the
budget of `MAX_SNAP_PLACES` (twenty thousand places) is filtered by the pointer's ray in one pass over
its triangles, in its own frame and before any of its points is carried into the world: a 100 000-
vertex body located a corner in **4.7 ms** (dev profile, best of five,
`a_hundred_thousand_vertex_body_answers_a_corner_of_one_frame`), asserted under a 20 ms ceiling. A
body inside the budget is cheaper still, because its places were derived once and its triangles are
ranked without the facing test.

**The chrome — the largest per-frame number and the least optimised part of the frame.** At 5 000
nodes a frame that changes nothing costs 9.5 ms; at 500 it is 1.7 ms. That is 1.9 µs per tree row,
which is the scene tree drawing a row per node without virtualisation. A cabinet of a few hundred
parts does not notice; a scene tree that is left expanded at 5 000 does. Candidate: draw only the
rows inside the visible rectangle and keep each row's galley between frames.

**The rebuild walk — 3.7 µs per node is suspicious.** A cache-hit node costs a `HashMap` lookup, a
`Placement` compose and a box union: tens of nanoseconds of arithmetic. The suspects, in the order a
profile would confirm them: the per-node `NodeGeometry` clone (five `Vec`s), the second full tree
walk inside `authored_lighting_with`, the per-panel `PanelEval` and `HoleInputs::capture`, and the
`SipHash` lookups in `EvaluationCache`. This is the first thing to profile, because it is the cost
the owner feels as "the editor thinks before it draws" on every drag.

**History — one document copy per edit, not per command.** A guarded edit (§1.1) still copies the
document for every command, because that copy is what protects a refused command from the steps
before it; an edit whose steps are planned copies it once. `Session` keeps `undo: Vec<Project>`, so
the entry itself is still the whole tree: 400 bytes per node plus every heap payload, and a kitchen of
10 000 nodes is 4 MB per undo entry. The fix is not alignment or padding: it is a delta entry, or
boxing `Panel` out of the `Node` enum so a camera no longer costs a panel's width.

**The tracer — GPU, laid out by hand, unmeasured in the small.** The BVH build on the CPU produces
`Face` at 144 bytes and a 216-byte build item per triangle; the traversal is a compute shader over
`GpuNode`s. Its costs are a `z3l render` timing, and there is no probe for the node layout yet — see
§2.3.

**The kept picture — 12 bytes a pixel of host memory between a run and its save.** A finished image
stays on the host so that saving never traces again (Y12): linear `f32` RGB is 12 bytes a pixel, so an
A4 plate at 300 dpi holds about 100 MB and a request at the crate's `MAX_PIXELS` cap about 192 MB,
beside the display-sized snapshot the page draws (`SNAPSHOT_LONG_SIDE`, at most 1024 pixels on its
long side, 16 MB read back). It is the price of writing the picture the person looked at; a second
run to save would cost minutes, not megabytes.

**The denoiser — the host, threaded, measured on one picture.** `denoise::Frame::filtered` runs the
configured à-trous levels over the traced picture, one pass per level, its rows shared between
threads; since Y41 the default is two levels and a render filters the direct and demodulated indirect
frames apart, so two frames each take that pass. The earlier three-level single-frame measurement
was **243 ms** for a 1280 × 960 frame on this machine's sixteen cores (0.2 s per megapixel), the
first version with one core and an index computed per tap taking 1.64 s; sharing the rows out and
clamping each tap's row and column once is what made the difference (Y4, ADR 0246). It is worth a
compute pass the day a render is shorter than its own filter — at 16 samples a small image nearly
is.

## 4. What to do next, in this order

1. **Stop welding the same edge list twice per mesh object.** The rebuild of `72.k3` (1.2 s,
   §1.1) is `solid_geometry` for 4 725 baked meshes and nothing else: `mesh_edges` 537 ms and
   `mesh_all_edges` 377 ms, against `object_mesh` 102 ms. Both walk the same 1.2 M triangles, quantise
   the same vertices to the micrometre and dedupe the same edges through two hashed sets — one of them
   (`mesh_all_edges`) serving only the optional *all surface edges* style. The keys are computed per
   edge instead of per vertex, the hasher is the default SipHash over a 48-byte key, and the second
   pass repeats the first one's work. The two named candidates: quantise each vertex once into an
   array indexed by vertex, and dedupe by sorting the keys rather than hashing them; then either the
   all-edges list is derived when the style is on, or one pass produces both. Missing edges would
   show as missing model lines, so it lands with a probe of the rebuild and a test that the edge lists
   of a cube, a sphere and a baked K3 mesh are unchanged, byte for byte.
2. **Virtualise the scene tree rows** (9.5 ms → under 2 ms at 5 000 nodes) if a profile still shows
   the chrome leading the frame.
3. **A/B `GpuNode` 48 vs 64** on `z3l render` with a fixed seed and sample count, and keep the answer
   with the number.
4. **Take the transform out of the vertex buffers**, which removes the last full-frame upload
   (~370 ms at 5 000 spheres).
5. **Shrink the history entry** (delta, or `Box<Panel>`), so a large scene stops paying 400 bytes per
   node per command.
6. **Shrink `Face` / the BVH build item** if the tracer's build ever shows up in a profile.

Landed from this list on 2026-12-10: the id → parent index in `Project`, which took the tree walk out
of every command (§1.2, K19), and the fastening resolve, which is now asked for where it is read
instead of on every dispatch (§1.1, ADR 0276). Item 1 above is what is left of the rebuild walk the
list asked to profile.

Each of these lands with its probe, its before/after number in `plan/debt.md`, and — when the decision
is not reversible — an ADR. A change that only borrows a faster-looking shape without a number is not
part of this list.

## 5. How to measure

- A probe is a `#[test]` whose name says what it costs (`an_edit_…`, `a_click_…`) and whose body
  prints its number with `println!`; run it with `cargo test -p app --lib <name> -- --nocapture`.
- Interaction budgets are asserted, not just printed: the pick probe fails at 20 ms, so a regression
  breaks the gate rather than a table.
- The upload and the frame need a real adapter; the headless render is `z3l render <scene> --size
  <w>x<h> --samples <n>` with the seed fixed, and a change is judged on the same target size.
- A `Vec` that is rebuilt every frame is visible as a rebuild whose cost tracks the node count while
  an unchanged rebuild tracks nothing: compare "an edit" with "a rebuild that changes nothing".

### 1.13 Adaptive GPU batch scheduler (Y65)

Y65 splits one sample into bounded rectangular tiles, each its own compute submit with in-flight one
(`crates/final/src/gpu/mod.rs::BatchScheduler`, `Tracer::trace_batches`). A row strip samples the
scheduler's current tile side, lays its columns out with that side, and the next strip reads the side
the completed strips adapted to, so the tiles cover every band pixel once. One tile is one command
encoder, one submit and one wait for that submission's own index
(`PollType::Wait { submission_index: Some(index), timeout: None }`); there is no artificial sleep, no
readback inside the tile loop and no partial-sample publication — progress advances and checkpoints
publish only after all tiles of a sample finish, and cancellation is checked after every batch.

`Uniform` carries `tile: [column, band-row, width, height]` in the band's coordinates; the shader
uses `col = tile.x + id.x` and `band_row = tile.y + id.y` while seeds, full-frame row/column, guide
and reservoir indices stay in the band's and full frame's own coordinates. The tile side starts at
64 × 64 px, is clamped to 48 px (36 workgroups, one wave on this GPU) .. 8192 px (a whole band),
quantised to the 8 px workgroup and adapted from each row strip's mean/max wall time: the default
target is 8 ms, the hard shrink threshold is 22 ms, growth smoothing is 0.15 and shrink smoothing 0.5
(area factor, then square root for the side). A reduced strip that does not get at least 10 % faster
restores the previous side and makes it the floor, so a target below the one-workgroup latency stops
at a usable tile instead of multiplying submissions. `Watch::batch_target` selects the target and
`Watch::batch_tile` overrides the starting side for experiments; the legacy `gpu_load_limit` still
has no effect (Y64).

Probe (`app::cli::render::tests::the_adaptive_batch_scheduler_measures_p50_p95_p99_and_throughput_for_4_8_16_32_ms`,
`#[ignore]`, needs `Z3L_SCENE`; dev profile, RTX 5060 Ti, 2026-12-22). The owner's 13 MB kitchen
file refuses to load in this build (schema 51 vs supported 62), so the same-schema heavy
`etalon-scene.z3l` (2.2 MB) was measured through its own camera at 1568 × 863, 6 samples, 24
bounces, denoise off. The single-tile-per-band baseline is the same scene with `batch_tile = 8192`
(3 submits per sample, wall 5.12 s, 1.58 Msample-px/s, batch p50/p95 275/310 ms):

| Target | Batches | p50 ms | p95 ms | p99 ms | max ms | Wall s | Msample-px/s | Loss vs baseline |
|---|---|---|---|---|---|---|---|---|
| 4 ms | 3708 | 7.88 | 9.66 | 10.44 | 12.55 | 26.92 | 0.30 | 81 % |
| **8 ms (default)** | **1388** | **8.68** | **10.38** | **11.08** | **12.60** | **11.35** | **0.72** | **54 %** |
| 16 ms | 702 | 10.33 | 19.68 | 21.14 | 28.23 | 8.26 | 0.98 | 38 % |
| 32 ms | 464 | 12.08 | 31.77 | 34.63 | 48.28 | 7.11 | 1.14 | 28 % |

The 4 ms target sits below the one-workgroup latency of this scene (~6.5 ms), so the scheduler rests
at its 48 px floor: its batch p95 is still within 16 ms but throughput is the worst. At the default
8 ms target the batch p95 is 10.38 ms and a cancel on this heavy scene (probe, default target) landed
in **11.98 ms** after 1 whole sample; the fixture cancel test
`final::device_tests::a_cancel_between_batches_stops_promptly_and_never_publishes_a_partial_sample`
measured **18.46 ms** (asserted ≤ 50 ms). Repeat runs of the default target varied through
0.61–0.72 Msample-px/s with machine load; the relative losses are the same within noise.

**Throughput tradeoff, not met ≤ 5–10 %.** Splitting a sample into ≤ 16 ms dispatches lowers GPU
occupancy: a 64–80 px tile is 4–13 thousand pixels, i.e. 130–200 warps of the ~1700 warps a full
occupancy needs on this 36-SM GPU, so pixels/s fall by roughly 2× at the 8 ms target. On this scene
saturating the GPU takes a ~270 × 270 px tile (~49 ms at full throughput), which conflicts with the
≤ 16 ms batch p95 and in-flight-one requirement. The 32 ms maximum-performance target still loses
28 %. Closing that gap needs a different scheduling mechanism (Y66 persistent worker with overlapping
work, or a lower per-pixel cost before occupancy widens), not a smaller pause or a smaller tile.
Re-run the probe on the owner's updated kitchen scene when it loads to confirm the absolute numbers.

Camera look profiles (U241) add no realtime viewport cost: the viewport stays linear and never
applies them. In the final-render look stage, the identity look returns the old map byte for byte
and every profile stage is gated by its own neutral value, so a scene with no look pays no extra
work. A non-neutral camera look runs O(pixels) passes once per tone/save: colour matrix and
transmission on linear radiance, tone curve with the curve, radial vignette, and deterministic
grain in display-referred values after denoise (the Render place re-tones its kept linear snapshot
without re-tracing). The metadata record grows by nine canonical look keys (`METADATA_VERSION` 3)
and the project schema by one optional `CameraLook` on the camera node (schema 63).

Fast tests added in `crates/final`: `a_tiled_sample_matches_a_single_tile_without_seams_or_drift`
(131 × 97 × 8, 32 px tiled vs one tile: raw sums, filtered picture and sample counts identical),
`a_cancel_between_batches_stops_promptly_and_never_publishes_a_partial_sample` (cancel between
batches, ≤ 50 ms, snapshots never name more than completed samples),
`gpu::tests::the_batch_scheduler_starts_at_64_and_adapts_with_bounds_and_smoothing`,
`a_batch_report_keeps_its_percentiles_and_exact_maximum` and
`the_sample_loop_is_tiled_with_in_flight_one_and_no_pause` (source check: per-submission wait, no
sleep, no readback in the loop, cancellation between batches). Y64's continuous full-speed path,
idle-repaint timers and live-pane draft tests remain (the old one-submit-per-sample source test was
updated to the Y65 tiled shape).


### 1.14 Persistent render worker, latest-wins preview states (Y66)

Before Y66 each request spawned a fresh thread (`z3l-final-render`, `z3l-render-draft`), moved the
`Tracer` through the join, and a camera movement or settle could cancel and recreate the heavy full
worker. Y66 keeps **one persistent worker per render place** (`app/src/render_place.rs::RenderWorker`,
thread `z3l-final-worker`): it owns the cached `Tracer` (compiled pipeline and per-revision BVH) and
serves every Interactive draft, Progressive preview and Final run until the place is dropped. The
background warm-up tracer is handed to the worker once; later requests never rebuild it. The queue
is latest-wins with one pending slot and one running request (`LatestWins`): a newer generation
replaces the pending request and cancels the running one at the next batch boundary; replaced or
refused requests complete as superseded instead of piling up. Each request gets a `generation` from
`Freshness::advance(revision)` and is tagged in `Progress::tagged` and `Snapshots::tagged`; the Y65
tile loop checks `progress.outdated()` (cancelled or stale generation/revision) after every batch,
and `Snapshots::publish` refuses a stale tag before a picture can enter the mailbox (with a
`rejected` counter). Priority rule: an automatic Progressive preview is refused while an explicit
Final render is running or pending, so stillness never starves Final; a new Interactive request from
movement supersedes Final, so an explicit render never starves motion; repeated movement coalesces
to one pending draft as in Y57.

Live-pane states: opening shows the saved picture or starts the cheap Interactive Preview (480 px,
4 raw samples, no host filter); after **800 ms** of stillness (inside the requested 600–1000 ms band,
`PROGRESSIVE_DELAY`) a live pane promotes to Progressive Preview (640 px, 8 raw samples); any camera
movement returns to Interactive Preview and cancels a running Progressive preview at the next batch
boundary; Final Render is the explicit Render action, cancellable at the next batch; changing the
scene revision makes the frozen preview `Run::is_current` false, drawing the Out of date badge even
while the Draft preview badge is shown. Y64's idle repaint timers (100 ms progress/final, 80 ms
draft) and no-auto-heavy-settle stay unchanged; the still-pane timer uses the 100 ms progress
cadence to wake for the 800 ms promotion.

Measurements (dev profile, RTX 5060 Ti, 2026-12-22):
- `render_place::tests::the_persistent_worker_outlives_draft_progressive_and_final_without_a_restart_storm`
  — same `ThreadId` and same tracer build count across Interactive draft, Progressive preview and
  Final run; no extra worker thread is spawned.
- `render_place::tests::the_latest_wins_queue_never_accumulates_and_never_starves_final_or_draft` —
  replacing pending drops the old request, running cancellation is immediate (checked at batch
  boundary), Progressive is refused during Final, movement cancels Final.
- `render_place::tests::a_still_live_pane_promotes_to_progressive_and_new_movement_returns_interactive`
  — 600/799 ms stay Interactive, 800 ms promotes to Progressive, movement returns Interactive.
- `final::gpu::tests::a_stale_generation_or_revision_stops_progress_and_refuses_snapshots` — stale
  generation or scene revision makes Progress outdated and rejects the snapshot before publication.
- Existing Y65 cancel test still measures **18.46 ms** fixture cancel (≤ 50 ms); Y65 heavy-scene
  cancel was **11.98 ms** after one completed sample; Y64/Y65 tile loop is unchanged apart from the
  stale-generation check (`progress.outdated()`).
- Existing ignored Y64 budget test `interactive_and_first_render_timings_meet_the_budget` in this
  dev build measured warm 1666.4 ms, first 880 × 600 picture **1485.7 ms**, completion 8249.3 ms
  under Y65's default 8 ms tiled scheduler; its old 150 ms first-picture budget predates Y65's
  documented tiled throughput tradeoff (Y65 note: 8 ms target loses ~54 % on the reference scene and
  small demo tiles hit the ~6–8 ms per-tile latency floor). It is kept as the historical Y64 probe,
  not tightened or loosened by Y66; real owner-scene measurements should be repeated after Y67/Y68.

Remaining risk: the per-place persistent worker still serialises one request per place and the
Progressive preview is a medium raw trace (not a full denoised accumulation); multi-place GPU
contention and FPS under an owner kitchen scene need live measurement on the target hardware.

### 1.15 Mode batch targets and balanced band tiles (Y70)

Y70 restores the first-frame latency and final throughput lost in Y65 without bringing back
pauses or full-FPS idle repaint. The Y65 probe on `etalon-scene.z3l` (1568 × 863, 6 samples,
24 bounces, no denoise, dev profile, RTX 5060 Ti) reproduced the regression: the 8 ms default
target measured 0.72 Msample-px/s and the first 880 × 600 demo picture 1485.7 ms against its
150 ms budget. Re-measured under the same conditions, the single-tile-per-band baseline was
**1.41 Msample-px/s** (historical Y65 note 1.58; the machine load varies a few percent).

Mode targets (`crates/final/src/gpu/mod.rs`):
- `INTERACTIVE_BATCH_TARGET = 8 ms` — the 480 px / 4-sample camera draft keeps short batches for
  a moving camera.
- `PROGRESSIVE_BATCH_TARGET = DEFAULT_BATCH_TARGET = 16 ms` — the Balanced preview band; p95
  14.31 ms ≤ 16 ms.
- `FINAL_BATCH_TARGET = 256 ms` — an explicit final render; the adaptive tile grows to the
  ~400 px square that occupies the device's SMs and restores 1.37 vs 1.41 Msample-px/s (97 % of
  the current single-tile baseline, 87 % of the historical 1.58). `Settings::batch_target`
  carries the target (default final) and `preview_batch_target` sets 8/16 ms for drafts/previews
  in `app/src/render_place.rs`.

Scheduler and layout: the initial tile side scales with the square root of the target's ratio to
8 ms (64 px at 8 ms, 90 px at 16 ms, 362 px at 256 ms), quantised to the 8 px workgroup and
clamped to 48..8192 px. Each band is partitioned by `tile_grid` into near-equal tiles
(`ceil(width/side)` columns of `ceil(width/columns)` px and the same for rows), so a 1568 × 318
band at 256 px becomes seven 224 × 159 tiles rather than full tiles plus a thin 62 px remainder
strip. One side is chosen per sample and adapted once after the sample from its slowest tile,
with a hard threshold `max(22 ms, 2 × target)` and the existing plateau floor; adapting per row
strip or on partial strips oscillated the side.

Measured target sweep, same scene/settings (batches, p50/p95/p99/max ms, wall s, Msample-px/s):

| Target | Batches | p50 | p95 | p99 | max | Wall s | Msample-px/s |
|---|---|---|---|---|---|---|---|
| 4 ms | 3762 | 7.95 | 9.77 | 10.43 | 11.96 | 27.59 | 0.29 |
| 8 ms | 2226 | 8.31 | 10.08 | 10.88 | 12.83 | 17.36 | 0.47 |
| 16 ms (Balanced) | 967 | 9.12 | 14.31 | 18.33 | 21.81 | 9.11 | 0.89 |
| 32 ms | 460 | 15.15 | 25.48 | 29.96 | 33.98 | 7.43 | 1.09 |
| 64 ms | 239 | 25.16 | 44.38 | 52.82 | 53.48 | 6.47 | 1.25 |
| 128 ms | 119 | 41.19 | 95.67 | 105.65 | 114.22 | 6.10 | 1.33 |
| 256 ms (Final) | 66 | 78.88 | 137.13 | 155.11 | 155.11 | 5.91 | 1.37 |
| single tile/band | 18 | 297.52 | 371.29 | 371.29 | 371.29 | 5.76 | 1.41 |

The 4 ms target sits below the small-tile floor; the conflict between ≤16 ms p95 and full
throughput is physical (a 64–100 px tile is only 130–300 warps of the ~1700 full occupancy
needs). Y70 tested multi-in-flight (2+, including 8 pending submissions) on the same heavy scene:
the single queue does not overlap tile submissions (per-tile intervals stayed at the single-tile
time) and deeper pending queues only lengthen the cancel/queue tail, so multi-in-flight was
rejected; larger tiles plus mode targets is the chosen mechanism (ADR 0396).

Cancellation: `wait_tile` polls each tile submission in `CANCEL_POLL_SLICE = 8 ms` slices and
checks `progress.outdated()` on timeout, so a 256 ms final tile answers a cancel without waiting
a whole batch. Heavy-scene cancel at the final target: **11.48 ms** after one completed sample
(asserted ≤ 50 ms; fixture cancel test remains ≤ 50 ms). A cancelled tile returns before progress
advances or a checkpoint publishes, so no partial sample is announced or published; the Y65 seam
and sample-count tests (`a_tiled_sample_matches_a_single_tile_without_seams_or_drift`,
`a_cancel_between_batches_stops_promptly_and_never_publishes_a_partial_sample`) pass unchanged
and the `a_tiled_sample` comparison now runs through the balanced grid.

First-frame/preview budget probe (`app::render_place::tests::interactive_and_first_render_timings_meet_the_budget`,
same dev build): background warm 1784.2 ms, **first 880 × 600 render picture 55.5 ms** (budget
150 ms; Y66 measured 1485.7 ms), done **642.0 ms**, interactive draft **44.1 ms**, preview after
moving during a full render **21.8 ms**, worst headless UI frame 9.6 ms during a draft and 0.4 ms
during a full render. Y64's no-pause/no-full-FPS repaint and Y66's persistent worker,
latest-wins queue, generation/revision stale checks and Interactive→Progressive→Final states are
unchanged.

Tests added/updated: `final::gpu::tests::the_balanced_tile_grid_covers_a_band_without_a_thin_remainder`,
`the_batch_scheduler_starts_at_64_and_adapts_with_bounds_and_smoothing` (mode targets and
sqrt-scaled initial tile), `the_sample_loop_is_tiled_with_in_flight_one_and_no_pause` (balanced
grid, `wait_tile` sliced poll, no pause/readback), `final::job::tests::a_final_render_defaults_to_the_final_batch_target_and_accepts_a_mode_override`,
`app::render_place::tests::preview_modes_use_the_interactive_and_progressive_batch_targets`; the
ignored 4/8/16/32/64-target probe now defaults to all five targets plus 256 ms and measures the
heavy final-target cancel.

### 1.16 Inter-process GPU and CI locks (I10, narrowed by I11)

Y62 serialized GPU tests inside one test binary with a process-local mutex and one shared device,
but separate test binaries, examples and concurrent `cargo xtask ci` runs in different worktrees
could still touch the GPU together; that recurred as an NVRM GSP/ctxBufPool GPU hang. Since I10
test processes take one shared inter-process lock before their first device; since I11 product
paths never wait on that test lock:

- `testkit::gpu_lock()` opens `std::env::temp_dir()/z3l-gpu-test.lock`, takes an exclusive
  `std::fs::File::lock` (MSRV 1.95) and keeps the open `File` in a `OnceLock` for the life of the
  process. A non-blocking `try_lock` first; on contention it prints one sentence naming the file
  (`gpu-lock: another process is using the GPU; waiting for ... to be released`) and blocks on
  `lock()`. There is no timeout: the OS releases the lock when the process exits or unwinds, so a
  panic cannot strand it, and a nested device request in one process reuses the `OnceLock` rather
  than deadlocking on itself.
- Callers are test processes and test builds only: `final::device_tests::gpu_device()`,
  `render::tests::gpu_device()`, `final/examples/train_denoiser.rs::gpu_device()`, the `#[cfg(test)]`
  preview device at `app/src/preview.rs::render_state()`, `app/src/ui_shots.rs::render_state()`,
  and the `#[cfg(test)]` branch of `app/src/cli/render.rs::device()`. The interactive editor and
  catalogue windows in `app/src/main.rs`, the non-test `create_render_state()` and the product
  `z3l render` command take no lock; I11 reduced `app/src/gpu_lock.rs` to a `#[cfg(test)]` delegate
  to `testkit` that the product binary does not compile. `render`'s NOOP-backend test device stays
  unlocked: it never touches a real GPU and would otherwise hold
  the GPU lock through non-GPU render tests.
- Since I12 the global `z3l-ci.lock` is removed (ADR 0399): CPU-only gates of different
  worktrees run in parallel, and the GPU lock is taken only by the opt-in GPU test processes
  (`cargo xtask test-gpu`, `--gpu`, or render/graphics changes in `cargo xtask ci --changed`).
  `cargo xtask ci` no longer serializes whole gates; it runs the task-scoped changed gate or the
  full CPU/meta gate with the GPU step conditional on render/graphics paths.

Cost: the GPU lock is process-lifetime, so the first GPU use in a test process holds it until exit;
another test process waits instead of running concurrently, while product windows and commands
never block on it. No timeout or stale-lock reclaim is needed because a dead holder's OS lock is
released automatically. Tests:
`testkit::tests::the_gpu_lock_serializes_two_processes_and_is_released_when_the_holder_exits`,
`xtask::tests::the_ci_run_takes_no_global_lock_and_every_test_gpu_device_creator_takes_the_gpu_lock`,
`xtask::tests::changed_render_paths_select_the_matching_gpu_suites`, and
`app/tests/gpu_lock_launch.rs::an_ordinary_product_command_does_not_wait_on_the_test_gpu_lock`.
ADR 0397 records the GPU lock; ADR 0399 records the opt-in GPU step, changed gate and removal of
the global CI lock.

### 1.17 GPU scene cache and selective invalidation (Y67)

**What was actually re-uploaded or rebuilt before Y67.** Profiling the two consumers:

- The viewport renderer (`crates/render`) already caches its scene resources: face and edge
  buffers per drawable by `(mesh Arc, transform, colour/ink, decor)` (`SlotCache`, X57), decor
  textures by `DecorId`, grid/polylines/envelopes by their own inputs (`Rebuilt`), the shadow map
  by upload generation and key-light direction, and the ground mask by upload generation, light
  and extent. A camera orbit rewrites only the camera uniform and the draw calls; it allocates no
  geometry buffer and rebuilds neither the shadow map nor the ground (`shadow_rebuilds`,
  `a_map_is_stale_when_the_scene_or_the_light_moves_and_not_when_the_camera_does`).
- The final tracer (`crates/final/src/gpu/mod.rs`) compiled its pipelines once per `Tracer`
  (persistent worker since Y66) and kept the BVH by one document revision, so a camera move did not
  rebuild the BVH. Every `render` call, however, still allocated a fresh photon grid, a fresh
  `scene_data` buffer, the whole band accumulator set (`GpuPixel` = 176 bytes per pixel, plus mix
  buffers, uniforms and a picture buffer), and every bind group; the decor texels, environment
  map and IES tables were re-packed and uploaded in `scene_data` on every request. A material
  edit or light edit bumped the same document revision, so `prepare` re-flattened the frame and
  rebuilt the BVH, faces and decor tables together. `EnvironmentMap` was deep-cloned into render
  settings and its texels repacked per draft request.

**Cache shape (Y67).** The tracer owns four keys — `Revisions { geometry, material, light,
camera }` — and three scene caches plus one run cache:

- `GeometryCache` (key: geometry revision): `Bvh`, its node buffer and world bounds. It also keeps
  the source-face index of each tree face so `Bvh::update_materials` can replace material records
  over the same triangle order without re-sorting or rebuilding the tree.
- `MaterialCache` (key: material revision): face records, emitters, shared-geometry instance
  records, static tables and decor texels/entries in one buffer (binding 3 combines them because
  the eight storage bindings per compute stage leave no ninth slot). A material edit updates the
  tree's faces in place when the triangles match, and rewrites these buffers; a geometry change
  rebuilds the BVH and the material cache; the decor bytes are uploaded only when the material
  revision changes.
- `LightCache` (key: light revision plus the actual `Lighting` and `EnvironmentMap` used by the
  run, so render settings that move without a document revision are still honoured): the
  environment map, IES profiles and portal meshes in a separate buffer (binding 4). A light edit
  replaces only this buffer; a material edit leaves it untouched.
- `RunCache` (key: image size, mix channels, reservoir switch, photon buffer size): band
  accumulators, mix buffers, uniforms, picture buffer, photon grid and bind groups. The shader
  overwrites accumulator sums at sample zero instead of adding to them, so the same buffers are
  safe across runs with no full clear; the photon grid is cleared before its pass. When a scene
  buffer is replaced the run keeps its buffers and recreates only the scene bind groups.
- The camera revision is deliberately not an input to any GPU upload: a camera turn changes
  `Uniform` per tile and nothing else, so the BVH, material/light buffers, run buffers and bind
  groups are all reused.

`app/src/document.rs` compares the previous and next `SceneFrame` on each rebuild
(`scene_build::geometry_changed` / `material_changed` / lighting equality) and bumps only the
affected revision: a colour/decor change moves material, a transform/mesh change moves geometry
and material, a light edit moves light, and a camera-only move advances `camera` alone while
`render_frame` stays cached.

**Counters and tests.** `Tracer` exposes measured counters (`build_count`,
`material_build_count`, `light_build_count`, `run_build_count`,
`bind_group_build_count`, `uploaded_bytes`):

- `a_camera_revision_turn_rebuilds_no_bvh_and_reuses_the_run_cache` — after one 32 × 24 render,
  a camera revision turn + render adds **0** geometry/material/light/run/bind-group builds and
  **0** uploaded bytes; returning to the first camera reproduces the first raw picture exactly
  from the reused accumulators.
- `a_material_edit_keeps_the_bvh_and_a_light_edit_rebuilds_only_light_tables` — a colour edit
  leaves `build_count` at 1 and moves `material_build_count` 1 → 2; a light edit leaves geometry
  and material builds unchanged, does not rebuild the run buffers, recreates only the scene bind
  groups and uploads only the small light tables (< 64 KiB on the fixture, where no HDRI is
  loaded; a 128 × 64 HDRI light table is 196,608 bytes); a transform edit finally moves
  `build_count` 1 → 2 and material 2 → 3.
- The ignored probe `scene_cache_probe_reports_uploads_and_selective_rebuilds` prints the same
  counters and timings at 480 × 270 (a draft-sized request) with a 128 × 64 HDRI; it is the
  repeatable measurement for a clean machine.
- `app::scene_build::tests::render_frame_comparisons_split_geometry_material_and_light` checks
  the document-level classification (`geometry_changed`, `material_changed`, lighting equality).
- Existing Y54–Y62 and Y64–Y70 tests remain: checkpoint pitch/reduce, checkpoint publication,
  last preview, draft coalescing, zoom/FOV, authored-camera aspect, seeded GPU tests, no pauses,
  tiled sample loop, persistent worker/latest-wins states, cancel timings and mode batch targets.

### 1.17 Adaptive Interactive Preview and explicit performance modes (Y68)

Y68 replaces the legacy GPU-load percent setting (removed from the UI in Y64) with one
**Performance** row in Quality ▸ Advanced, as workspace view state (`render_performance`) with EN/RU
messages and no document edit. The three explicit modes select preview policy only:

| Mode | Preview batch target | Adaptive preview | Preview budget |
|---|---|---|---|
| Interactive | Y70 `INTERACTIVE_BATCH_TARGET` 8 ms | Interactive starts 320 px; Progressive starts 480 px | 66 ms per sample (~15 FPS) |
| Balanced (default) | Interactive 8 ms / Progressive 16 ms (`PROGRESSIVE_BATCH_TARGET`) | Interactive starts 480 px; Progressive starts 640 px | 100 ms per sample (~10 FPS) |
| Maximum | `FINAL_BATCH_TARGET` 256 ms for previews | Interactive starts 480 px; Progressive starts 960 px | 500 ms per sample (~2 FPS) |

Final Render is never affected by the mode: every mode uses the page's full requested resolution,
samples, denoise quality and `FINAL_BATCH_TARGET` 256 ms, and the final picture/metadata are not part
of the mode setting. Y70's mode targets (8 / 16 / 256 ms), `tile_grid`, one-in-flight submit/wait and
8 ms cancel poll stay; Y64's no pauses / idle repaint timers, Y65's tiled scheduler, Y66's persistent
worker / latest-wins queue / stale generation-revision checks and Y67's scene cache stay unchanged.

Adaptive preview shapes:

- **Interactive Preview** is 320–480 px at **1 sample** with the existing cheap raw draft path (no
  host Denoise, learned pass, light mix or time budget), so a moving camera stays responsive.
- **Progressive Preview** starts after the 800 ms stillness promotion, is 480–960 px, accumulates up
  to `PROGRESSIVE_SAMPLES = 16` raw samples, and carries `PROGRESSIVE_TIME_BUDGET_SECONDS = 2.0 s`
  as a bounded GPU wall-clock budget, so it stops on the last whole sample before the budget.
- Each completed preview adapts its own long side by the square root of the measured per-sample time
  against the mode's budget, with a 0.75–1.5× dead band, 8 px quantization and hard clamps to
  320..=480 px (Interactive) and 480..=960 px (Progressive). Changing mode resets the two scales to
  the new mode's starting sizes.

Tests and measurements (dev profile, RTX 5060 Ti, 2026-12-23):

- `render_place::tests::performance_modes_replace_gpu_load_and_never_change_the_final_render` —
  mode is carried as `PerformanceMode`, legacy `gpu_load_limit` remains 100 (no pause) and Final's
  request, bounces, samples and 256 ms target are identical across all three modes.
- `render_place::tests::preview_performance_modes_map_to_y70_targets_and_adaptive_resolution_bands`
  — explicit 8/16/256 ms mapping, sample counts (Interactive 1, Progressive 16) and Progressive's
  2.0 s budget; Final always 256 ms.
- `render_place::tests::adaptive_preview_resolution_stays_inside_its_band_and_shrinks_or_grows_with_measured_time`
  — slow samples shrink to the floor, fast samples grow to the ceiling, dead-band samples stay put,
  all inside 320–480 / 480–960 px; mode change resets to the mode's starting sides.
- `render_place::tests::a_preview_request_uses_the_adaptive_band_and_progressive_accumulates_samples`
  — GPU requests: Interactive mode starts 320×180/1 sample, Balanced interactive 480×270/1, Maximum
  interactive 480×270/1, Maximum Progressive 960×540/16; final unaffected.
- `render_place::tests::a_still_progressive_preview_accumulates_samples_while_the_camera_stays_still`
  — measured on the fixture: 320×180 Balanced Progressive completed all **16 samples in 1777.4 ms**
  (inside the 2 s budget) and published the accumulated picture; the progress counter advanced
  while still.
- `render_place::tests::an_explicit_final_render_is_identical_under_every_performance_mode` —
  48×32×4 final raw and filtered pictures are byte-identical under Interactive, Balanced and
  Maximum; resolution and sample count unchanged.
- `ui::render_page::tests::the_performance_mode_row_replaces_gpu_load_in_advanced_and_offers_three_modes`
  — Advanced row present, removed GPU-load labels absent, Balanced default, switching to Maximum,
  both languages have labels/hints.
- `ui::settings::tests::the_render_performance_mode_defaults_to_balanced_and_survives_a_restart` —
  Balanced default, all modes round-trip JSON, an old `render_gpu_load` workspace opens Balanced,
  unknown mode refused.
- `app::frame_tests::the_performance_mode_row_lives_in_the_workspace_and_never_moves_the_document`
  — row drawn EN, active place change writes `render_performance` to the workspace file, document
  revision unchanged.
- `app::ui_shots::the_render_performance_row_is_painted_in_both_themes_and_languages` (ignored GPU
  shot) wrote `target/ui-shots/render-performance-{dark,light}-{en,ru}.png`; the crop of the 320 pt
  rail shows `Performance` / `Производительность` and `Balanced` / `Сбалансированный` readable,
  not clipped or overlapping, same row order in both themes.
- The opt-in GPU suite (`cargo xtask ci --changed`, I12) passes for final, render and app; the app
  test process now serializes `preview::render_state()` and CLI `device()` GPU tests through one
  `test_serial()` mutex so the Y43 timing probe (first 880×600 picture **56.4 ms**, interactive
  draft **28.7 ms**) is not measured against a concurrent CLI render, and the Y61 live-pane shot
  waits for its first one-sample Interactive draft before reading the run.

### 1.18 Viewport depth-of-field preview (U240)

Dev profile, real adapter (RTX 5060 Ti), 2026-12-23, the demonstration scene at 1280×800, probe
`the_viewport_dof_preview_costs_a_bounded_gather_per_frame` (`app/src/scene_build.rs`, run with
`cargo test -p app --bin z3l -- --ignored --nocapture`), best of 20 completed frames (`submit` +
`device.poll(wait_indefinitely)`):

| Viewport frame at 1280×800 | One frame | inFPS |
|---|---|---|
| DoF preview off (zero extra passes) | 159 µs | 6 285 |
| DoF preview on, 16-tap gather at 12 pt radius cap | 295 µs | 3 389 |
| **Added by the preview pass** | **136 µs** | — |

The probe also asserts the pass count: off frames run no DoF pass after warm-up, and each on frame
runs exactly one 16-tap gather. The measured cost is well below the 1.5 ms acceptance budget, so
the half-resolution composite fallback was not taken and the full-resolution preview ships. The
renderer test `the_depth_of_field_preview_blurs_only_the_view_that_asks_for_it` runs the same
scene with the pass off, on and off again: off is byte-identical to the sharp baseline, on differs
by >100 pixels with one pass, and the neighbour/off view adds no pass. `docs/decisions/0403-…md`
records the decision; the off view's zero extra resources is structural (`ViewSpec::dof == None`
skips the whole block before the lazy `Dof` pipeline is ever built).
### 1.19 Fast render overlay over the authored camera view (Y69)

The overlay draws one fast preview plate inside the authored camera view's U213 dashed frame,
aligned to the camera film aspect (`camera_render_frame`/`camera.size`) and painted under the dashed
border, gizmos, aim/focus handles and selection overlays. It reads the Render place's look, lights,
environment, materials, bounces and quality read-only, forces area = Whole frame, and uses its own
preview place and persistent worker through the existing Y66/Y68/Y70 latest-wins/preview pipeline:
one-sample interactive draft first, then progressive accumulation to the chosen quality sample
count and time budget (the 2 s Y68 preview budget when the chosen budget is 0), with no learned
pass or final grid. The preview long side is capped to the physical long side of the on-screen
frame inside the mode's adaptive band (Interactive 320–480, Progressive 480–960); the chosen
sample count and budget reach the request unchanged. Hide/Show keep the kept picture and a running
trace; Clear/Cancel cancel and drop the overlay state and textures immediately while the worker
stops at its existing batch boundary; no document, undo, workspace or Render-place kept-picture
state is written.

Measured in the dev profile on the RTX 5060 Ti (2026-12-23) on the still-life sample camera, 8
chosen samples, 8 bounces, overlay frame capped to its on-screen 3:2 plate
(`render_place::tests::fast_overlay_timing_probe_reports_first_picture_done_cancel_and_ui_frame`):

| Measure | Value | Budget / note |
|---|---|---|
| First overlay picture (interactive draft, 1 sample) | **32.8 ms** | <= 150 ms |
| Done (chosen 8 samples accumulated) | **861.2 ms** | progressive after 800 ms stillness + 8 samples |
| Cancel/Clear control latency | **0.02 ms** | UI action cancels/drops state; worker stops at the existing Y65/Y70 batch cancel budget |
| Worst headless UI frame during the overlay | **14.90 ms** | <= 33 ms |

Tests: `render_place::tests::an_overlay_preview_caps_its_resolution_and_accumulates_to_the_chosen_samples`
(GPU: 1920 × 1080 film capped to 320 px, aspect kept, draft 1 sample, progressive total 4 samples),
`overlay_preview_respects_frame_cap_chosen_samples_and_budget`,
`an_overlay_only_promotes_progressive_when_it_has_samples_to_accumulate`,
`clearing_an_overlay_cancels_and_drops_its_run_and_picture_state`;
`frame_tests::the_fast_render_overlay_*` (strip in the camera frame, both languages, Hide/Show,
Cancel/Escape, Clear, auto-clear on camera/view/scene actions, out-of-date on document and render
setting changes, no revision/undo); ignored GPU shots
`ui_shots::the_fast_render_overlay_is_painted_in_both_themes_and_languages` wrote
`target/ui-shots/camera-fast-render-{idle,done,hidden,outdated,clear,running}-{dark,light}-{en,ru}.png`
and asserted the plate keeps the camera's 3:2 aspect, reaches `Ready`, and leaves the U213 frame in
place.

### 1.20 Volumetric light in the final render (Y72, reworked by Y76)

Y72 added an opt-in global homogeneous fog/haze medium (`crates/final/src/volume.rs`,
`final::Volume`) with single scattering from the key/sun, physical-sky sun and point lamps,
glass transmittance through the existing `visibility` traversal (Fresnel + Beer–Lambert), HG
anisotropy, four fixed stratified steps per camera sample and a 100 m cap. Y76 replaced the
homogeneous veil with dust light shafts: no camera transmittance or uniform glow (air outside a
shaft leaves the surface picture identical to volume off), deterministic static world-space 3D
value-noise fBm bands (three octaves, existing `value_noise`, no new binding) with a smooth
distance/height envelope, four-tap deterministic penumbra cone, and three uniform words per
volume (`volume`, `volume_color`, `volume_shape`) with still no new storage binding. Off stays
the default and byte-identical, and the shader skips the volume branch when density is zero or
the frame has no sun/sky/point light.

Cost probe `final::device_tests::volume_cost_probe_reports_overhead_against_volume_off` (dev
profile, RTX 5060 Ti, 2026-12-24, interior-daylight-glass fixture plus a sun and one point lamp,
4 samples, best of five after warmup; asserts ≤20 % preview / ≤25 % final over OFF):

| Shape | Volume off | Volume on (4 steps, 4-tap penumbra) | Overhead |
|---|---|---|---|
| Preview 320×180, 4 spp, 16 ms target | 150.3 ms | 156.8 ms | **+4.3 %** |
| Final 960×540, 4 spp, 256 ms target | 478.3 ms | 525.0 ms | **+9.8 %** |

Hard budgets stay unchanged with volume off (Y70 Balanced p95 ≤16 ms, cancel ≤50 ms, Y68
adaptive preview and Y69 overlay); a volume-only setting change touches only the uniform so Y67
scene cache rebuilds/upload counters stay at zero. Extinction stays in `1/m` in the setting and
uniform and is converted once to `1/mm` at the shader volume block and in the CPU helpers (Y75);
the Y76 on-state defaults are density 0.1 `1/m`, brightness 2.0, anisotropy 0.5, noise scale
1.8 m, band depth 0.85 and falloff 6 m, and 0.1 `1/m` over a 4000 mm room stays a light dust
(optical depth 0.4, no veil because there is no camera transmittance). CPU tests
(`crates/final/src/volume.rs`) cover validation by field name, noise determinism/range/banding,
envelope distance/height monotonicity, HG normalization, units, single-scatter scaling and
off/zero identity; opt-in GPU tests cover off/zero byte identity, unlit background equality
with the volume on (no veil), opaque blocking, tinted glass attenuation, point lamp glow
localization, anisotropy, spatial density variation, a smooth penumbra border, distance
falloff and a sunlit-room render (mean brightness 0.0274 off → 0.0465 on, no darkening) whose
evidence PNGs are `target/volume-shafts-off.png` and `target/volume-shafts-on.png`. UI shots
`target/ui-shots/render-volume-{dark,light}-{en,ru}.png` verify the Setup Volume section in both
themes/languages.

### 1.21 Resuming a full render from its accumulated samples (Y74)

A resumable full render (`Settings::with_resume`, enabled by the Render place's
`render_settings`) now keeps one pinned accumulation in the persistent worker's `Tracer`: the
band accumulators (`GpuPixel` = 176 bytes per pixel, with the per-pixel `sum.w` counts, guides,
second moments and direct/indirect parts), the light-mix channels and reservoir records in the
mix buffers, the photon grid, the scene bind groups and the global `samples_taken` count. The
pinned run is separate from the ordinary `RunCache`, so drafts, progressive previews and the
overlay at another size cannot evict it. The check is one exact `TransportKey` equality (scene
revisions, camera, effective lighting and environment map, width/height/frame/window, bounces,
clamp, spectral, volume, photon settings, reservoir settings, light-mix channels/ids, retire and
minimum samples); exposure, Look, denoise strength/levels and the learned pass are post-only and
re-filter the kept sums without tracing.

Raising Samples from 32 to 64 traces exactly the 32 missing samples and dispatches no photon
pass (the preserved deterministic grid is reused); a target at or below the kept count performs
no trace and reads back the kept sums. The resumed raw sums and filtered picture are bit-identical
to an uninterrupted 64-sample render in the plain, early-retirement, no-retire, reservoir,
light-mix and photon-map modes; a resume allocates no new run buffer and uploads no byte. The pin
is capped at `MAX_PINNED_BYTES` = 1.5 GiB (the same ceiling as the light-mix and reservoir caps):
a larger run renders normally but is released when it answers, so the next render starts fresh
from sample zero. A cancel or failure drops the pin because a sample may be half written; a fresh
start on a reused run cache clears the reservoir half before sample zero. Only the full Render
place participates: the overlay and preview drafts run with resume off and keep their own scope.
Tests: `crates/final/src/gpu/mod.rs` unit tests cover the fingerprint fields, the pin budget and
`Progress::resume_from`; opt-in GPU tests
`a_resumed_render_matches_an_uninterrupted_one_in_every_mode`,
`a_changed_transport_input_starts_fresh_from_sample_zero`,
`a_post_only_change_reuses_the_accumulation_and_a_target_at_or_below_it_traces_nothing`,
`a_pinned_full_render_survives_an_intervening_run_at_another_size`,
`a_cancel_during_a_resumed_run_stops_at_a_sample_boundary_and_drops_the_pin` and
`the_entry_point_resumes_after_a_post_only_settings_change_and_reports_the_new_target`;
`app/src/render_place.rs` checks the resume switch is on only for full renders and covers
`changing_samples_up_continues_the_full_render_to_the_new_target`.

### 1.22 Final render speedup Phase 1 (Y77)

The first unbiased speedup phase touches only `crates/final` and keeps the RGB default picture on
the reference fixtures byte-for-byte at the working sample count. Three changes are in the tracer:

- **Any-hit shadow traversal.** `shader.wgsl` gains `intersects_face` and `trace_any_hit` (both
  ordinary and two-level instanced trees, with the same cached path-entry stack) for shadow rays.
  The host marks a frame in the new `Uniform.scene_flags` word (`x`: one when any face has
  `finish.w > 0`), derived from the material cache; a frame with no transmissive pane material
  makes `visibility` an opaque any-hit test that returns blocked/unblocked without building a hit
  face, normal or material. A frame with a pane keeps the existing ordered `trace` loop so
  Fresnel/Beer–Lambert and multi-interface semantics are unchanged. No new storage binding is used.
- **Cached traversal entry distance.** `trace`, `trace_template` and `trace_instanced` store each
  pushed child's entry distance alongside its node index in a `StackItem` stack entry and compare
  that stored value with the current best on pop, instead of calling `bounds_entry` a second time
  for every node.
- **Three-axis binned SAH.** The tree already evaluated all three centroid axes at 16 bins per axis;
  the stale module comment claiming only the widest-spread axis is corrected, and a regression test
  pins a case where the cheapest split is on a non-widest axis (two rows spread widely along X but
  optimally split along Y).
- **One-step volumetric sampling.** The volume loop now takes one jittered, stratified position
  along the camera ray per sample (`sample_1d(4, sample, pixel_seed)`) with pdf compensation
  (uniform position on the segment has density `1/distance`, so the in-scatter weight is
  `distance` instead of the old four-segment `distance / 4`). `VOLUME_STEPS` is 1 in both the
  shader and `volume.rs`, cutting volumetric visibility rays by 4x with the same expected integral.

Measured on the RTX 5060 Ti, dev profile, 2026-12-24:

| Reference bench fixture (32x24, 64 spp) | Before RMSE / PSNR | After RMSE / PSNR | Limit |
|---|---|---|---|
| interior-daylight-glass | 0.295178 / 33.36 dB | 0.295178 / 33.36 dB | 0.45 |
| glossy-metal-lacquer | 0.070889 / 31.55 dB | 0.070889 / 31.55 dB | 0.12 |
| caustic-through-pane | 0.007124 / 37.44 dB | 0.007124 / 37.44 dB | 0.03 |
| wood-and-parquet | 0.001441 / 38.41 dB | 0.001441 / 38.41 dB | 0.01 |

The pane fixtures (`interior-daylight-glass`, `caustic-through-pane`) exercise the pane-aware path;
the opaque fixtures exercise the any-hit fast path, and both match the stored references exactly.

Timing probe (`app::cli::render::tests::the_adaptive_batch_scheduler_measures_p50_p95_p99_and_throughput_for_4_8_16_32_ms`,
studio-still-life at 1568x863, 6 spp, 24 bounces, 256 ms final target; wall/throughput):

| Measure | Before | After |
|---|---|---|
| Wall (6 samples) | 0.42 s | **0.40–0.41 s** |
| Per-sample wall | ~70.0 ms | **~66.7–68.3 ms** |
| Throughput | 19.27 Msample-px/s | **19.81–20.21 Msample-px/s** |

Volume cost probe (`final::device_tests::volume_cost_probe_reports_overhead_against_volume_off`,
interior-daylight-glass + sun + one point lamp, 4 spp, best of five; compared with the Y76 baseline
on the same fixture/probe):

| Shape | Before off / on | Before overhead | After off / on | After overhead |
|---|---|---|---|---|
| Preview 320x180, 4 spp | 150.3 / 156.8 ms | +4.3 % | 151.8 / 156.4 ms | **+3.0 %** |
| Final 960x540, 4 spp | 478.3 / 525.0 ms | +9.8 % | 479.2 / 511.5 ms | **+6.7 %** |

Volume behaviour tests stay green: off/zero byte identity, unlit air unchanged (no veil), opaque
blocking, tinted glass attenuation, point-lamp glow, anisotropy, spatial banding (uniform CV 0.0147
vs banded 0.1714 after; 0.0116 vs 0.1514 before), smooth penumbra border (10 intermediate columns),
distance falloff and the sunlit-room evidence (mean off 0.0274 -> on 0.0465). CPU tests cover the
new `scene_flags` uniform mapping and the three-axis SAH split regression; opt-in GPU tests compile
and run the new shader paths through the reference bench and volume suite.

### 1.23 Final render speedup Phase 2: true ReSTIR DI and stochastic secondary NEE (Y78)

The direct-light reservoir is now a one-winner ReSTIR DI estimator instead of the Y29 source-sample
pool. `reservoir_target` evaluates the target `p_hat` (colour and luminance) and its source density
`q` without any visibility() call; `reservoir_light` runs weighted reservoir sampling over the fresh
candidate(s) and the geometry-compatible spatial neighbours (one winner per pixel from the previous
sample), stores `W = sum(w)/(M * p_hat(winner))`, and traces one visibility ray for the final sample.
The 128-byte per-pixel reservoir record still lives in the `light_mix` buffer (two bounce depths in
two halves, two `vec4`s per record, no new binding): light word, `uv`, `W`, position and a packed
f32 integer carrying sample count, material hash and octahedral normal. Spatial reuse rejects
neighbours whose normal differs by more than 25 degrees, whose relative depth or world proximity
exceeds 10 %, or whose material hash differs; the area-light solid-angle Jacobian is the ratio of
the stored neighbour source density to the current source density. In opaque frames the fresh
candidate's single shadow ray is reused as its visibility (visibility reuse) so a stored winner is
never an occluded sample; pane frames keep the unshadowed target and trace the selected winner's
glass-aware visibility once, preserving glass transmittance. The per-vertex shadow budget falls
from the pool's tens of rays to one ray per reservoir vertex.

`direct_light` takes a `stochastic` flag for `bounce >= 1 && reservoir_active`: one NEE class among key, point,
area, emitting face and environment is selected by vertex contribution weights (area radiance × area ×
exposure, point watts × exposure / 4π, key irradiance, emitter count and environment intensity) and
its contribution is divided by the class probability, so a secondary vertex traces one NEE shadow
ray instead of up to five.

Measured on the RTX 5060 Ti, dev profile, 2026-12-24:

| Probe | Result |
|---|---|
| Reference bench (4 fixtures, 32x24, 64 spp) | RMSE/PSNR unchanged: interior 0.295178 / 33.36 dB, glossy 0.070889 / 31.55 dB, caustic 0.007124 / 37.44 dB, wood 0.001441 / 38.41 dB |
| Reservoir fixture (48x36, 32 spp, 8 ceiling lamps + 4 half-hidden windows) | off error 0.09164, on error 0.12145 (one-shadow visibility-reuse noise floor); mean 0.03837 on vs 0.03967 reference; deterministic on repeat |
| Y29 source-pool baseline on the same fixture (from plan/notes/Y29.md) | off error 0.09167, on error 0.06127 with up to 45 shadow rays per vertex |
| Secondary-bounce NEE | one selected class shadow ray per vertex instead of up to five |
| Reservoir GPU tests | `a_reservoir_cleans_many_lights_and_a_partly_hidden_window_at_thirty_two_samples` and `a_reservoir_that_is_off_is_the_same_picture_and_its_light_count_is_refused_by_name` green |

The Y78 one-winner estimator keeps the mean within 5 % and the error within 40 % of the off path on
the half-hidden-window fixture at one shadow ray per reservoir vertex; the old multi-ray source pool
was quieter on that fixture at the cost of tens of shadow rays, which is the trade this phase makes.

### 1.24 Final render quality and GPU pipeline Phase 3 (Y79)

Four device-side improvements in `crates/final`:

- **Bounded VNDF sampling** (`bsdf.rs`, `gpu/shader.wgsl`): the opaque GGX reflection lobes draw
  the visible normal from the reflection-validity cone's eigenbasis ellipse (Eto and Tokuyoshi 2023).
  The quadratic form `2 p_z (Vh·p) - Vh_z |A p|²` is decomposed by a symmetric 3x3 Jacobi solver; the
  eigenbasis ellipse of valid normals is sampled directly with no below-horizon rejection and the
  pointwise `p_vndf / q` density ratio reweights both the sample and the pdf. The glass pane interface
  (reflection and frosted transmission) keeps the Heitz VNDF draw so its Fresnel/refraction and
  measured frosted-spread picture stay unchanged; the opaque metal, dielectric, coat and anisotropic
  lobes use the bounded draw.
- **32-dimensional Sobol table** (`sampler.rs`, `gpu/layout.rs`, `gpu/shader.wgsl`): the direction
  table now carries 32 dimensions (the original eight rows plus Joe and Kuo's continuation), uploaded
  as 1024 words to the same static tables binding. The shader keeps the surface pair's Owen scramble
  per bounce and assigns the area and emitting-face light-strategy pairs to disjoint dimensions by
  bounce (`DIMENSIONS = 32`, 16 pairs available), so secondary light draws do not repeat the surface
  pair. Every one of the 32 individual dimensions is verified as a 1D net.
- **GPU à-trous, firefly and distance passes** (`gpu/denoise.wgsl`, `gpu/denoise.rs`): prepare,
  3x3 luminance-median firefly guard, distance-gradient, edge-avoiding à-trous levels (direct and
  demodulated indirect split, variance- and signal-guided) and the blended combine now run as compute
  passes on the band accumulators directly before the learned pass. The row-padded band slice is
  gathered by GPU copies from the neighbouring band accumulators; the CPU `denoise::Frame` filter
  remains the reference for headless tests and the budget diagnostic fallback (`keep_single`).
- **Batched final submissions and convergence compaction** (`gpu/mod.rs`, `gpu/compact.wgsl`):
  final mode (`FINAL_BATCH_TARGET`) packs up to `BATCH_TILES = 64` tile dispatches into one command
  buffer and one completion wait; each band's uniform buffer holds 64 aligned dynamic-offset slices,
  so no tile waits for another before its uniform is written. After `MIN_SAMPLES` a 8x8-block
  compute pass compacts block activity into a small flags buffer; the host reads it once and folds
  fully converged tiles out of later batches. Per-pixel retirement remains in the shader.

Measured on the RTX 5060 Ti, dev profile, 2026-12-24:

| Reference bench (32x24, 64 spp) | Y78 before RMSE / PSNR | Y79 after RMSE / PSNR |
|---|---|---|
| interior-daylight-glass | 0.295178 / 33.36 dB | 0.295154 / 33.36 dB |
| glossy-metal-lacquer | 0.070889 / 31.55 dB | 0.011730 / 47.18 dB |
| caustic-through-pane | 0.007124 / 37.44 dB | 0.008707 / 35.70 dB |
| wood-and-parquet | 0.001441 / 38.41 dB | 0.001441 / 38.41 dB |

The glossy fixture drops from 31.55 to 47.18 dB (the bounded draw spends no samples on
below-horizon normals); the pane fixtures move by a few thousandths and stay well inside their
limits. The bounded sampler removes all below-horizon rejection on the rough grazing fixture
(`bounded_vndf_removes_below_horizon_rejections_and_keeps_the_density`); the wider Sobol table's 32
individual dimensions are each verified as a 1D net.

Batching probe on the small two-quad fixture (512x384, 8 spp, 32 px tiles, same GPU):

| Mode | Batches | p50 / p95 batch | Wall |
|---|---|---|---|
| Per-tile (`16 ms` target) | 323 | 0.13–0.20 / 0.29–0.99 ms | 0.12–0.20 s |
| Batched final (`FINAL_BATCH_TARGET`) | **10** | 3.13–3.59 / 5.31–7.21 ms | 0.13 s |

Submitting 323 per-tile waits as 10 batched submissions leaves throughput unchanged on this tiny
fixture while cutting queue submissions and fences 32x; on a real final plate the same shape keeps
the GPU busy across a tile batch. The converged-tile compaction test (`a_converged_tile_is_compacted_out_after_min_samples`)
confirms a constant-environment 40-sample request stops submitting after `MIN_SAMPLES` (32 batches
instead of 40, sample count 32), while retirement off keeps all 40 submits and samples.

### 1.25 Viewport render quality Phase 4: SSAO, rotated Poisson PCF and unified tone curve (Y80)

Three viewport improvements in `crates/render`:

- **Screen-space ambient occlusion** (`ao.rs`, `ao.wgsl`): a lazily built per-view post pass reads
  the resolved colour and the multisampled depth attachment after the scene view pass. The shader
  reconstructs the pixel's world position from depth, takes a finite-difference normal (nearest
  neighbour per axis, slivers skipped so silhouettes never grow a dark outline), and gathers a
  16-tap cosine-weighted hemisphere at a 90 mm world contact radius with a per-pixel interleaved
  gradient rotation. Two coplanar-corrected shadow tests are untouched; the pass runs only for a
  view that drew opaque faces, creates no resources for wireframe/empty/stencil-only views, and
  copies its result back per view region.
- **Rotated Poisson-disk PCF** (`scene.wgsl`): the key-light shadow comparison now takes 16 taps in
  a unit-disk Poisson kernel rotated by a hash of the surface point, at 1.35 texels, instead of the
  fixed 3×3 box. The world-space hash keeps the rotation stable while the camera orbits and varies
  across a board so a penumbra does not band.
- **Unified viewport tone curve** (`scene.wgsl`, `ViewSpec::tone`): `Filmic` is the Narkowicz ACES
  fit matching `final::image::aces` and `Look`'s default; `Agx` is the AgX-like inset/log/
  smoothstep/outset curve with the same constants as `crates/final/src/look.rs`. The shell passes
  the Render place look-curve selection into every view, so viewport material colours and
  highlights follow the final render's curve before sRGB encoding. Default Filmic keeps the
  previous viewport bytes for an untouched workspace.

Measured on the RTX 5060 Ti, dev profile, 2026-12-24, the demonstration scene at 1280×800, probe
`the_viewport_dof_preview_costs_a_bounded_gather_per_frame` (`app/src/scene_build.rs`, run with
`--ignored --nocapture`), best of 20 completed frames (`submit` + `device.poll`):

| Viewport frame at 1280×800 | U240 baseline | Y80 |
|---|---|---|
| Shaded frame, DoF off (SSAO + PCF now on) | 159 µs | **444 µs** |
| DoF preview on, additional gather | +136 µs | **+131 µs** (575 µs total) |

SSAO + the 16-tap rotated PCF add about **285 µs** to a 1280×800 shaded frame: the frame stays
well under 0.5 ms (about 2 250 inFPS on the simple probe) and far inside the 16 ms interaction
budget. The AO pass is skipped entirely for non-shaded views and empty frames
(`ambient_occlusion_darkens_a_cabinet_corner_and_leaves_an_open_board_alone` asserts one pass per
shaded view and none for wireframe); the DoF preview's own gather still costs about 131 µs. The
visible result is checked by the offscreen shots `target/ui-shots/ambient-occlusion-corner.png`,
`ambient-occlusion-open.png`, `shadow-map-shelf.png` and `shadow-map-open.png` (AO darkens the
right-angle corner while the far half of the same board stays unchanged; PCF softens the shelf
penumbra).

### 1.26 Parallel independent bodies and content-addressed evaluation (M73)

`mesh::evaluate_geometry_batch` evaluates independent object bodies with Rayon, one kernel per
worker and one result slot per input, so the answer keeps the input order. `EvaluationCache` also
keeps a content-addressed table beside its per-node entries: a payload is hashed canonically, the
full payload is verified before a hit is accepted (so a hash collision only makes a larger bucket),
and two nodes with equal parameters — twin boards, repeated spheres — reuse one derived body.
`ContentCache` and its deterministic FNV-1a digest live in `param`; the engine's node report builds
its rows in parallel and keeps the document order.

Dev profile, 2026-12-25, 32 independent spheres of radius 8–39 mm at 64×32 facets on 16 workers;
probe `parallel_bodies_are_measured_against_the_sequential_loop` (`crates/mesh/src/lib.rs`, run with
`cargo test -p mesh --lib parallel_bodies_are_measured -- --ignored --nocapture`):

| 32 spheres, dev profile | wall |
|---|---|
| sequential evaluation through one kernel/cache | 153.5 ms |
| `evaluate_geometry_batch` (16 workers) | **20.1 ms** (7.6×) |

The result is deterministic (`a_parallel_batch_is_deterministic_and_matches_the_sequential_order`);
the content cache is verified by `equal_panels_share_one_content_addressed_derivation_and_changed_content_does_not`
and the collision-safe key by `a_digest_collision_keeps_both_keys_apart` in `param`.

### 1.27 Final-render parity baseline and benchmark (Y82)

The honest baseline is a fixed scene and profile instead of the earlier mismatched comparison
(1440×810 vs 1920×1080, missing Sun key/Ceiling fill/world in the Z3L copy, 24 vs 12/6 bounces,
clamp 0 vs 10). The owner's etalon kitchen is copied to a scratch path and reduced to the same
five lights as the live Blender copy with `app/tests/recipes/render/etalon-parity.jsonl` (deletes
node 123 `Sun key` and 125 `Ceiling fill`); `app/tests/recipes/render/parity.json` fixes
1920×1080, 512 samples, 12 bounces, clamp 10, exposure 1.0, scene camera, no studio or global
light, denoise and retirement on. The remaining known differences from Cycles are stated in the
manifest's README: total 12 vs 12 max/6 diffuse bounces (Y88), Narkowicz ACES filmic vs ACES 1.3,
own à-trous/learned denoiser vs OIDN, and linear 512 vs adaptive 0.01.

Every `z3l render` now prints one timing line and every `render-batch` variant records a `timing`
object in `metadata.json`: wall, process CPU (Linux `/proc/self/schedstat`), GPU batch wait total,
samples/s, build/trace/denoise phases and batch percentiles. The tracer exposes
`Tracer::last_timing() -> RenderTiming`; `build` is the scene upload/BVH/light-table preparation
(where the BLAS/TLAS build joins in Y84), `trace` is the sample loop and `denoise` is read-back,
filtering and the learned pass.

Measured 2026-12-25 on the RTX 5060 Ti, dev profile, `etalon-parity.z3l` (127 nodes, 5 lights):
`target/debug/z3l render-batch ... --manifest app/tests/recipes/render/parity.json --sweep
samples=8,16,32,64`:

| Samples | Wall s | CPU s | GPU batch s | samples/s | Build ms | Trace ms | Denoise ms | p95 batch ms |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 8 | 22.592 | 2.760 | 20.014 | 734 282 | 1642.3 | 20 077.5 | 785.3 | 1255.2 |
| 16 | 38.618 | 1.442 | 37.617 | 859 120 | 0.0 | 37 656.8 | 872.0 | 657.6 |
| 32 | 71.595 | 1.686 | 71.116 | 926 811 | 0.0 | 71 173.6 | 358.8 | 587.6 |
| 64 | 139.663 | 3.043 | 139.167 | 950 218 | 0.0 | 139 253.7 | 351.5 | 567.4 |

The 64-sample rate 950k samples/s agrees with the research baseline (0.96M); 512 samples on the
same 1920×1080 frame extrapolates to about 1117 s (18.6 min), against Cycles 38.1 s on its 5-light
copy — the same ~29× per-pixel gap, now with the resolution matched. The first variant also pays
the dev-build scene upload (1.64 s) and first-dispatch warm-up; a single small `z3l render` prints
separate wall and CPU including device/shader setup outside the phases.

The reproducible quality+speed probe is the ignored
`the_render_benchmark_measures_phases_samples_per_second_and_quality`
(`cargo test -p final --lib <name> -- --ignored --nocapture`): interior fixture 32×24 at 64 spp,
wall 1.162 s, build 1121.3 ms, trace 39.8 ms, denoise 0.5 ms, 1 233 591 samples/s in the trace,
RMSE 0.295154 against the stored reference (limit 0.45). The four-fixture reference bench stays
within every limit: interior 0.295154, glossy 0.011730, caustic 0.008707, wood 0.001441.

### 1.28 Hardware ray-tracing scene builder (Y84)

The final render's hardware ray-tracing path now builds its acceleration structures from the same
`Bvh` the software tracer uses: one compact `Float32x3`/`Uint32` vertex-index BLAS per unique
geometry template, one `OPAQUE` TLAS instance per placement with a row-major 3×4 rigid transform and
the instance index as the 24-bit `custom_data` key, and an explicit mapping table from
`(template, geometry, primitive_index)` to the `Bvh` face id (`crates/final/src/gpu/rt.rs`,
`layout::GpuRtTemplate`). The cache keeps topology, vertex, instance-transform and material keys
separate, so a transform-only move rebuilds the TLAS without any BLAS, a vertex edit rebuilds the BLAS
and TLAS while keeping the mapping, a topology edit also rebuilds the mapping, and a material edit
touches no acceleration structure. `Tracer` enables the builder only on devices that advertise
`EXPERIMENTAL_RAY_QUERY`; the software shader remains the integrator until Y85, so images are
unchanged.

Measured 2026-12-25 on the RTX 5060 Ti, dev profile, probe
`the_rt_scene_build_probe_measures_blas_and_tlas_cost`
(`cargo test -p final --lib <name> -- --ignored --nocapture`), 8 192-template-face grid shared by
65 instances (532 480 logical faces, 426 260 bytes uploaded):

| RT scene build | Wall |
|---|---:|
| plan conversion + buffer/AS creation + upload | 549 µs |
| BLAS (one template) + TLAS (65 instances) GPU build | 435 µs |
| transform-only rebuild of all member instances (TLAS only) | 582 µs |

The transform-only update reports `blas_builds=0`, `tlas_builds=1`, `mapping_builds=0` and uploads no
buffer bytes. The ignored GPU tests `the_rt_scene_builder_maps_primitive_face_instance_and_barycentrics`
and `the_rt_scene_cache_rebuilds_blas_tlas_and_mapping_by_what_changed` assert face/instance/
barycentric parity with the CPU BVH and the cache invalidation split; all GPU tests remain opt-in
(`#[ignore]`, `cargo xtask test-gpu`) under ADR 0417.

### 1.29 Hardware ray-query closest-hit integrator (Y85)

The final render now compiles two variants of the same integrator from one source: the software BVH
shader and an RT shader assembled by `gpu::rt_shader_source()` from `shader.wgsl` plus
`trace_rt.wgsl` (`enable wgpu_ray_query;`, the traversal block replaced by ray query, the unused BVH
`nodes` binding removed). The RT traversal maps `instance_custom_data / geometry_index /
primitive_index / barycentrics` back to the existing `Face` and interpolates its normals manually;
the analytic lights, portals, emitters, samplers, NEE/MIS and all material lobes are unchanged.
Camera-hidden faces are skipped by advancing `tmin` past the hit; opaque any-hit shadows and the pane
visibility loop call the same RT closest-hit (all BLAS geometry remains `OPAQUE`). `Tracer::trace_backend`
reports the active backend and `Tracer::set_trace_backend` switches between `RayQuery` and `Software`
for A/B; a device without `EXPERIMENTAL_RAY_QUERY` or a failed RT pipeline compile falls back to the
software pipeline, and `Tracer::rt_integrator_available()` exposes the compiled-path fact.

The RT scene builder's separate mapping, template and instance-key buffers are now one storage buffer
(`layout = [template_base, template_count, instance_base, instance_count]` in `Uniform.rt`), so the RT
variant adds one storage binding in group 2 beside the TLAS and stays at the eight-storage-bindings
limit without raising a device limit. The table buffer keeps the Y84 cache split: transform-only and
vertex-only edits upload no table words, topology edits rebuild the mapping, and material edits touch
no acceleration structure.

Measured 2026-12-25 on the RTX 5060 Ti, Vulkan, NVIDIA 620.85.02, dev profile:

- Parity probe `the_rt_integrator_matches_the_software_bvh_on_a_small_frame` (48×32, 16 spp, tinted
  glass pane in front of the panel): software 6.90 ms (3 561 896 samples/s), RT 5.57 ms (4 409 853
  samples/s); raw linear frames differed by max 0.000000 and mean 0.000000 (assertion tolerance
  1e-2 max / 1e-4 mean).
- A/B probe `the_rt_integrator_ab_probe_measures_samples_and_rays_per_second` (320×180, 16 spp,
  921 600 primary rays, 128×128 grid floor = 32 768 triangles, build excluded from the trace phase):
  software 33.74 ms (27 318 476 samples/s = 27 318 476 primary rays/s), RT 14.46 ms (63 746 682
  samples/s = 63 746 682 primary rays/s), **2.33×** on the traversal-bound scene. A trivial two-quad
  fixture is dispatch/BSDF-bound and shows essentially parity (19.30 ms vs 18.76 ms at 320×180,
  32 spp), so the gain tracks traversal work, not a fixed multiplier. The path integrator's total
  rays per sample are not counted by this probe; the printed rays/s is primary rays/s (one per pixel
  per sample), equal to samples/s.
- First compilation of the new RT WGSL on this machine took several minutes in a debug process;
  subsequent processes hit the driver's shader cache. Pipeline caching and cross-vendor RT matrix
  remain Y87.

All opt-in GPU tests stay `#[ignore]` under ADR 0417; the new probes are opt-in and
`the_rt_integrator_variant_parses_as_wgsl_before_any_device_sees_it` is a non-GPU parser test.

### 1.30 Hardware ray-query shadows and glass (Y86)

The RT visibility path now replaces the software shadow loop rather than borrowing its edge cases
through the closest-hit tracer. Every BLAS stays `OPAQUE` (wgpu 30.0.2 still has no WGSL candidate
intersection). An opaque scene (`scene_flags.x == 0`) answers a shadow segment with one
`RAY_FLAG_TERMINATE_ON_FIRST_HIT` query in `gpu/trace_rt.wgsl` (`trace_any_hit`); a scene with glass
keeps the ray origin fixed and walks repeated closest-hit queries (`rt_closest`), advancing `tmin`
past each interface with `rt_advance` (up to 32 steps) and accumulating the same Fresnel,
refraction scale and Beer-Lambert absorption as the software pane loop (`visibility_transport`).
The software shader keeps the equivalent `visibility_transport` inside its traversal block, so the
integrator, portals, emitters, area/sun MIS, camera-hidden shells and photon/volume callers are
unchanged. Camera-hidden faces still block shadow rays because the RT visibility queries do not
decline them; they are skipped only for camera rays.

Measured 2026-12-25 on the RTX 5060 Ti, Vulkan, NVIDIA 620.85.02, dev profile, opt-in ignored GPU
tests (`cargo test -p final --lib <name> -- --ignored --nocapture`), software BVH vs RT on the same
prepared tracer, raw linear frames, retire off:

| Probe | Frame | Software trace | RT trace | Max abs diff |
|---|---|---:|---:|---:|
| Opaque sun + area shadow (`the_rt_opaque_shadow_queries_match_the_software_bvh_for_sun_and_area_lights`) | 48×48, 32 spp | 11.06 ms | 10.63 ms | 0.000000 |
| Thin 0.5 mm + 16 mm tinted panes and opaque blocker, bounces 1 (`the_rt_glass_shadow_queries_match_the_software_bvh_across_thin_and_thick_panes`) | 48×32, 32 spp | 9.04 ms | 7.44 ms | 0.000000 |
| Portal + emitting face (`the_rt_portal_and_emitter_shadows_match_the_software_bvh`) | 32×24, 32 spp | 49.62 ms | 37.37 ms | 0.000000 |

The small opaque frame is dispatch-bound and shows near parity; the portal frame has enough
visibility work to show the RT gain (1.33×). All three frames match the software BVH within the
Y85 tolerance (max 1e-2, mean 1e-4); the glass probe also asserts the panes dim the floor with the
expected tint and the opaque blocker still stops the shadow. Existing pane-shadow (Y37-style),
hidden-shell, portal and Y85 parity/AB tests remain green on the RT adapter.

### 1.31 Cross-vendor RT capability, backend metadata and perf gate (Y87)

The render backend is selected from runtime adapter feature bits and the one-triangle smoke probe,
never from a vendor or driver string: an adapter that advertises `EXPERIMENTAL_RAY_QUERY`, opens a
device with it and passes the smoke traces `gpu-rt`; an adapter without the feature, a refused
device request, a failed shader/driver path or a failed smoke falls back to the WGSL software BVH and
traces `gpu-software` on the same GPU. No AMD hardware or driver stack is present on this machine:
`lspci` lists only the NVIDIA GB206 (`0x10de`/`0x2d04`) and `/usr/share/vulkan/icd.d` holds only
`nvidia_icd.json` (no RADV/AMDVLK or lavapipe ICD), so the AMD Radeon runtime check itself could not
be executed here. The vendor-independent path is exercised instead by the opt-in test
`available_adapters_report_vendor_backend_feature_and_smoke_selection`, which enumerates every
adapter, logs vendor/device/API/driver, feature bit, smoke result and software-only fallback, and by
`a_device_without_the_ray_query_feature_traces_on_software_and_records_gpu_software`, which opens
the same adapter with the feature disabled and renders on the software BVH.

Measured 2026-12-25 on the RTX 5060 Ti, Vulkan, NVIDIA 620.85.02, dev profile, single process:

| Check | Result |
|---|---|
| Adapter candidates | `NVIDIA GeForce RTX 5060 Ti` (Vulkan, vendor `0x10de`, device `0x2d04`, feature supported=true) and `NVIDIA GeForce RTX 5060 Ti/PCIe/SSE2` (GL, feature supported=false; could not open a device headless) |
| Default probe | `EXPERIMENTAL_RAY_QUERY supported=true, ray query smoke passed, tracing path: hardware ray query`; smoke `hit=true t=1 primitive=0 custom=7` |
| Software-only fallback (`allow_ray_query=false`) | probe records `hardware ray query disabled by the caller`, `tracing path: software BVH`; tracer `trace_backend = Software`, `rt_integrator_available = false`, 16×16 1 spp renders and metadata records `backend=gpu-software` |
| Render benchmark (`the_render_benchmark_measures_phases_samples_per_second_and_quality`), interior 32×24 @64 spp | wall 1.069 s, build 1046.1 ms, trace 22.5 ms, denoise 0.4 ms, 2 183 485 samples/s trace (45 977 samples/s wall), RMSE 0.295154 (limit 0.45), device `hardware ray query` |

The per-sample trace rate is the perf-gate number: `PERF_GATE_MIN_TRACE_SAMPLES_PER_SECOND =
100_000` and `PERF_GATE_MAX_WALL_SECONDS = 5.0` are generous opt-in floors on the fixed 32×24
fixture, chosen to catch a traversal/integrator collapse (the measured rate is ~22× above the floor)
without pretending one GPU's rate is a cross-device promise. The measured rate and wall time print
with the device sentence above the assertions, and `render-batch` records each variant's
`timing` and device facts in `metadata.json`.

A saved picture's canonical metadata block moves to `METADATA_VERSION = 4` and records the
deterministic device facts: `backend` (`cpu`, `gpu-software` or `gpu-rt`), `adapter_name`,
`adapter_vendor`, `adapter_device`, `adapter_api`, `adapter_driver`, `adapter_driver_info`,
`ray_query_supported` and `ray_query_enabled`, in fixed canonical order. Runtime timings stay out of
the embedded block so the same render still writes byte-identical files (ADR 0389, Y82): `z3l
render` prints the timing line and device sentence, and `render-batch` stores timing plus the
device/backend object in `metadata.json`. A version-3 picture is refused by name, as the
pre-1.0 format rule requires.

### 1.32 Lobe bounce budgets and the indirect clamp (Y88)

The tracer now separates total, diffuse, glossy and transmission bounce budgets (defaults
12/6/8/12, `Uniform::budget.xyz`) and carries a separate indirect radiance clamp (default 10 linear,
`Uniform::budget.w`) beside the total sample clamp, which stays off by default. Metadata
`METADATA_VERSION` is 5 and records the new fields. The shader tags each scatter's lobe, ends a path
when any budget is reached, clamps the indirect sum before adding it to the direct sum, and keeps
the tracer's 1e6 total ceiling.

Measured 2026-12-25 on the RTX 5060 Ti, Vulkan, NVIDIA 620.85.02, dev profile, single process, the
Y82 parity scene `target/final/y82/etalon-parity.z3l` at 1920×1080 with the parity manifest (same
binary/RT backend on both sides; the "before" manifest sets 24/24/24/24 and both clamps off):

| Samples | Profile | Wall s | CPU s | GPU batch s | samples/s | Build ms | Trace ms | Denoise ms |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 8 | before 24 bounces, clamps off | 5.287 | 1.534 | 3.691 | 3 137 743 | 1192.8 | 3710.9 | 357.5 |
| 8 | Y88 12/6/8/12, indirect clamp 10 | 3.725 | 1.614 | 1.900 | 4 453 283 | 1297.6 | 1917.6 | 372.2 |
| 16 | before 24 bounces, clamps off | 7.808 | 0.397 | 7.382 | 4 249 246 | 0.0 | 7400.5 | 365.8 |
| 16 | Y88 12/6/8/12, indirect clamp 10 | 4.084 | 0.317 | 3.607 | 8 123 344 | 0.0 | 3625.6 | 336.0 |
| 32 | before 24 bounces, clamps off | 15.378 | 0.737 | 14.755 | 4 315 053 | 0.0 | 14777.5 | 539.4 |
| 32 | Y88 12/6/8/12, indirect clamp 10 | 7.821 | 0.514 | 7.172 | 8 484 694 | 0.0 | 7193.3 | 567.2 |

Quality on the same frame (8-bit toned PNG, 16 spp): before mean luminance 85.852, after 78.305; a
run with the new bounce budgets and indirect clamp 0 reads 78.307, so the 9 % mean drop is the
12/6/8/12 bounce budget matching the reference, not the clamp. A run with old 24-bounce budgets and
indirect clamp 10 reads 85.850. On the 640×360 raw (no denoise, no retire) frame at 32 spp the 5×5
bright-speck count falls 2191→1906 and mean luminance 86.73→78.99. The opt-in GPU tests
`the_lobe_bounce_budget_limits_diffuse_depth_and_defaults_match_the_reference` and
`the_indirect_clamp_bounds_fireflies_and_keeps_sub_threshold_energy_and_colour` pass (manual
single-process run; GPU gates stay paused under ADR 0417). The stored reference bench stays inside
all four limits (interior 0.295154, glossy 0.011730, caustic 0.008678, wood 0.001441); the
32×24@64 spp benchmark probe prints trace 22.7 ms, RMSE 0.295154.


### 1.33 Adaptive sampling retirement threshold (Y89)

`RETIRE_RELATIVE_ERROR` moved from 0.01 to 0.12 with the 1.5-sigma bound unchanged
(`RETIRE_ERROR_BAR = 0.08`). On the Y82 parity scene at 1920×1080, 512 samples, same RTX 5060 Ti,
Vulkan, dev profile, single process: `--no-retire` took wall 117.4 s / trace 111.4 s, while the
default retired 74.5 % of pixels to a mean of 349.58 samples/pixel and took wall 103.9 s / trace
98.06 s (11.5 % less wall, 12.0 % less trace, 31.7 % fewer pixel-samples). The 8-bit mean luminance
moved 82.361→81.511 (−1.03 %) with PSNR 44.36 dB against the full render; raw linear means stay
within 1.2 % per channel. At a bar of 0.10 the trace fell to 81.2 s but the mean moved 2.65 % and
PSNR fell to 39.24 dB, so the 0.08 bar is the measured balance. The opt-in GPU test
`early_retirement_stops_a_distribution_of_pixels_without_moving_the_picture_mean` (96×72×64
two-board fixture, single process) reports floor 5 610 / middle 969 / complete 333 pixels, 44.5 %
samples saved, raw mean +0.05 %, RMSE 2.684 (47.27 dB) against the full render.

### 1.34 Unified importance-selected light source (Y90)

`direct_light` now makes one unified per-vertex importance draw over the active key, point,
rectangular, emitting-face bundle and environment sources instead of tracing every light class at
the primary vertex and using class-power weights at secondary vertices. The selected leaf's
probability multiplies every area/portal/emitter/environment density and divides delta terms, and
the BSDF-hit branches recover the same probability, so the two- and three-strategy power heuristics
stay unbiased; the light-mix channel is tagged from the selected source and the opt-in reservoir
still owns point/area at its two vertex depths. Measured on the RTX 5060 Ti, Vulkan, NVIDIA
620.85.02, dev profile, single process:

- On the eight-lamp/four-half-hidden-window reservoir fixture (48×36, 32 spp, 24 bounce), the
  default off path's relative error against a 512-sample reference fell from 0.08013 to 0.03403
  (−58 %) and wall time from 1.659 s to 1.556 s (−6 %), because each vertex traces one shadow ray
  instead of a point and a rectangle ray. The opt-in reservoir's error stayed 0.127 and its mean
  0.03838 against reference 0.03978; its test now guards that measured noise floor rather than
  comparing against the improved off path.
- The 32×24@64 spp interior benchmark probe trace time dropped from 22.2 ms (Y89) to 17.3 ms
  (−22 %) with unchanged RMSE 0.295974 (limit 0.45); all four stored reference-bench limits pass at
  interior 0.295974, glossy 0.011741, caustic 0.009573 and wood 0.001829.
- The new mixed fixture (floor, key, three point lamps, one window, one emitting panel, uniform
  environment) at 40×30, 64 spp has relative picture error 0.01660 and a 13.2 ms trace; its mean
  luminance is 0.07431 against 0.07421 at 512 spp. CPU tests in `crates/final/src/light.rs` check
  the importance draw's distribution and the unbiasedness of dividing by the selection probability.


### 1.35 Keyed Vulkan pipeline cache for the final renderer (Y91)

The first `z3l render` process after a driver shader-cache change spent 89.4 s of CPU inside
`create_compute_pipeline` on the RTX 5060 Ti (Vulkan, NVIDIA 620.85.02, dev build), matching the
143 s RADV cold-start observation in the render plan. The tracer now creates a
`wgpu::PipelineCache` when the device enables `Features::PIPELINE_CACHE` behind one audited
`unsafe` call (ADR 0423), passes it to every compute pipeline it builds (software and RT
integrator, photon, reduce, denoise/compaction and neural), and the shell stores its blob in a
keyed, checksummed envelope in `<config>/render-pipeline-cache.bin` (adapter/vendor/device,
backend, driver/driver-info, wgpu version, shader build id over every WGSL source, layout
revision). A foreign, corrupt, truncated or oversized file is ignored; a blob wgpu rejects falls
back to an empty cache and, if validation still fails, to no cached blob.

Measured 2026-12-25 on the same adapter, dev profile, single process, 32×24 1 spp `z3l render
--camera fit --no-denoise` of `app/tests/recipes/wardrobe-start.z3l`, fresh `XDG_CONFIG_HOME`:

| Run | Wall | CPU | Tracer build | Shader modules | Pipelines | Cache file |
|---|---:|---:|---:|---:|---:|---|
| 1, cold (no cache file) | 90.826 s | 90.150 s | 89.420 s | 50.0 ms | 89.365 s | written, 2 013 906 B |
| 2, cached key | 2.986 s | 2.940 s | 1.627 s | 50.1 ms | 1.575 s | loaded, 2 013 764 B payload |
| 3, cached key | 3.167 s | 3.093 s | 1.711 s | 53.3 ms | 1.657 s | loaded |

The compile-phase probe (`the_pipeline_cache_probe_measures_compile_phases`, opt-in `#[ignore]`)
separately measured Naga on the two integrators (software parse 22.9 ms + validate 2.0 ms, RT parse
20.5 ms + validate 1.9 ms), an in-process cold tracer 1 763 ms versus cached 1 480 ms (the driver's
own shader cache was already warm in that process), and the first render/submit after a cached
tracer at 1 018 ms. `a_pipeline_cache_blob_round_trips_and_a_broken_one_falls_back` (opt-in GPU)
proves a fresh blob round-trips, a garbage blob still constructs the tracer, and the fallback
renders. CPU tests cover the key's invalidation on every field, envelope corruption/truncation/
trailing/oversize, the shader build id and key-matches-`Cargo.lock`; the app store test proves a
missing, foreign-key or corrupt file is ignored. Pipeline caching saves driver compilation only;
Naga validation (~50 ms per process here) remains. RADV was not available on this machine (Y87), so
the 143 s RADV number was not re-run.

### 1.36 Standalone CPU path tracer backend (Y92)

`crates/final/src/cpu.rs` is an independent path tracer that runs on the host with no
`wgpu::Device`: it reads the same `scene::SceneFrame` and material/decor records, reuses the CPU
references the shader transcribes (`bsdf.rs`, `ray.rs`, `bvh.rs`, `sampler.rs`, `light.rs`) and
shares the render contract — `Settings::with_backend(Backend::Cpu)`, CLI
`--backend cpu|gpu-software|gpu-rt|auto`, `Progress`, `Snapshots`, time budget, early retirement,
AOVs, light mix, spectral transport, volume and the host à-trous filter — returning the same
`Pictures`. `render-batch` records `backend=cpu` in every variant and its top-level device object;
the CPU backend refuses the photon map, direct-light reservoir and learned denoiser by name
(`FinalError::CpuUnsupported`). No `rayon` or SIMD dependency was added: the measured work is
single-threaded and deterministic, and a profiling pass is the prerequisite for threading it.

Measured 2026-12-25, dev profile, single process, no GPU device opened:

| Probe | Scene / settings | Result |
|---|---|---:|
| `the_cpu_backend_renders_the_fixture_without_a_device_and_is_deterministic` / opt-in `the_cpu_backend_matches_the_gpu_software_backend_within_tolerance_and_is_measured` | 32×24, 16 spp, fixture with panel + floor + key | 0.014 s wall, 865 383 samples/s; CPU/GPU-software raw RMSE printed 0.00000 (tolerance 0.0064) |
| CPU vs GPU software, raw images | `studio-still-life.z3l`, 48×36, 32 spp, `--no-denoise --no-retire` | mean abs diff 0.77 / 255, RMSE 1.78 / 255 (noise-level) |
| CPU `z3l render --backend cpu` | `studio-still-life.z3l`, 32×24, 32 spp, `--no-denoise --no-retire`, cached scene | trace/build phase 117.8 ms (≈209 k samples/s); wall 3.37 s includes the shell's 3.1 s scene evaluation |
| CPU `render-batch --backend cpu` | `studio-still-life.z3l`, 16×16, 1 and 2 spp | 21–22 ms per variant (mostly Soup/BVH rebuild of the studio), metadata `backend=cpu` on both variants |

Tests: pure `final` unit tests cover a lit/shadowed fixture without a device, determinism for a
pixel seed, snapshot publication, cancel, time budget, named refusals, raw/filtered pictures and
`Settings::with_backend`; CLI/app tests cover `--backend` parsing, refusal of an unknown backend
and a headless CPU render embedding `backend=cpu` metadata; the opt-in GPU test compares the CPU
and GPU-software physical pictures on the small fixture and prints the CPU rate.

### 1.37 Final-render light-parity baseline freeze (Y95)

The T0 baseline for the Blender-light-parity track is a self-contained fixture, frozen profile and
reference picture, measured against the renderer code at commit `70153d5` (Y95 changes only the
fixture, reference picture, test harness and documentation; `crates/final` rendering code is
unchanged). Measured 2026-12-26 on the RTX 5060 Ti (NVIDIA 620.85.02, Vulkan, dev profile,
`gpu-rt` hardware-ray-query backend), single process. The fixture is
`app/tests/recipes/render/light-parity.z3l` (built from `light-parity.jsonl`: a room with a window
opening, a table, a pillar and a brass cylinder under one sun, one point lamp and one rectangular
area window); the profile is `parity.json` (1920×1080, 512 samples, 12/6/8/12 bounces, indirect
clamp 10, exposure 1.0, scene camera, no global light or studio, denoise and retirement on).

| Check | Wall s | CPU s | GPU batch s | Samples/s wall | Build ms | Trace ms | Denoise ms | Trace samples/s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Light-parity fixture, 1920×1080 @ 512 spp (frozen run) | 36.475 | 2.977 | 34.238 | 29 107 364 | 1371.7 | 34 369.4 | 703.5 | 30 890 330 |
| Same fixture and profile, repeat run | 44.937 | 3.013 | 34.620 | 23 625 875 | 1437.7 | 34 749.5 | 633.2 | 30 552 477 |
| Existing Y82 parity scene (`etalon-parity.z3l`), 64 spp | 10.832 | 2.009 | 8.941 | 12 251 633 | 1252.8 | 8 970.0 | 582.2 | 14 794 857 |
| Existing Y82 parity scene (`etalon-parity.z3l`), 512 spp | 61.836 | 1.834 | 61.149 | 17 169 203 | 0.0 | 61 231.9 | 578.1 | 17 338 716 |

The two light-parity renders produced byte-identical PNGs (RMSE 0.000000, pixels and metadata
both equal). The wall rate is sensitive to process scheduling and the one-time build phase (the
repeat's trace was 1.1 % slower while its wall was 23 % longer, so the frozen throughput number is
the trace-phase samples/s, matched against the Y87 perf-gate convention). The stored reference is
`app/tests/recipes/render/light-parity-reference.png`; `light-parity-gate.json` freezes the RMSE
limit 0.002 normalised sRGB channel RMSE (0.51 of one 8-bit code value) and the 30 890 330
trace samples/s rate, whose 90 % floor is 27 801 297 samples/s. The gate command is
`cargo test -p app --bin z3l the_light_parity_baseline_holds_its_quality_and_throughput -- --ignored --nocapture`
(about 50 s wall; it also re-checks the device name and `gpu-rt` backend). The CPU-only companion
`the_light_parity_fixture_has_sun_point_area_and_the_frozen_gate` checks the scene's three lights,
the profile, the reference picture and every gate field without opening a device.

The existing four-fixture reference bench (`crates/final/src/device_tests.rs`, 32×24, 64 spp
against the stored 2048-sample linear references) stays inside every limit; one run printed:

| Fixture | RMSE / limit | Wall s | Build ms | Trace ms | Denoise ms | Trace samples/s |
|---|---:|---:|---:|---:|---:|---:|
| interior-daylight-glass | 0.295974 / 0.45 | 3.327 | 1045.5 | 17.1 | 0.5 | 2 879 033 |
| glossy-metal-lacquer | 0.011741 / 0.12 | 1.777 | 11.0 | 25.0 | 0.5 | 1 967 838 |
| caustic-through-pane | 0.009573 / 0.03 | 1.757 | 11.1 | 35.2 | 0.6 | 1 395 485 |
| wood-and-parquet | 0.001829 / 0.01 | 1.736 | 0.3 | 10.6 | 0.6 | 4 628 706 |

The 32×24 benchmark probe (`the_render_benchmark_measures_phases_samples_per_second_and_quality`)
printed wall 1.066 s, build 1048.0 ms, trace 17.4 ms, denoise 0.5 ms, 46 114 samples/s wall and
2 827 358 samples/s trace, RMSE 0.295974. The existing legacy byte-identity probes all passed:
`a_scene_without_a_portal_renders_the_same_bytes`,
`a_render_through_a_pinhole_is_the_render_it_always_was`,
`a_legacy_gpu_load_value_never_pauses_and_keeps_the_picture_identical`,
`a_photon_map_that_is_off_is_the_same_picture_and_its_settings_do_not_leak`,
`a_reservoir_that_is_off_is_the_same_picture_and_its_light_count_is_refused_by_name`,
`a_render_without_an_environment_map_or_sky_is_the_old_picture_byte_for_byte` and
`volume_off_and_zero_density_leave_the_picture_byte_identical`; the checked-in project scene
golden, exporter package golden and catalogue record golden tests also pass.

The gate rule for T1–T4 is: quality within the stored reference limits (the new light-parity RMSE
limit and the four-fixture bench limits), throughput not below 90 % of the frozen 30 890 330
trace samples/s on the same fixture and profile, and byte-identical output for fixtures that only
use legacy settings.

### 1.38 Dust shafts from every light source and persisted volume settings (Y94)

Y94 extends the dust medium (`crates/final/src/volume.rs`, `cpu.rs`, `gpu/shader.wgsl`) from
key/sun/sky-sun/point to every light class: rectangular area lights/windows, emitting faces, the
physical sky dome, HDRI environment maps and the uniform studio environment, with the same
glass-aware visibility, plus per-light `volume_scatter` and world `emitters`/`environment` gates.
The new sources each add one sampled shadow evaluation per camera sample (area face, emitter
triangle, sky/HDRI/environment direction); the existing key/sun/point path and the OFF path are
unchanged, and a volume whose sources are gated off is byte-identical to volume off. The volume
uniform keeps its three `vec4` words: the two previously unused `w` lanes now carry the
environment and emitter gates, so no binding or buffer changed. The Render place's volume settings
(enabled, density, colour, brightness, anisotropy, noise scale, band depth, falloff and both
gates) are persisted in workspace settings (`RenderVolumeSettings`), so they survive restarts and
apply across scenes.

Measured 2026-12-26, dev profile, CPU backend, single process:
`cargo test -p final --lib dust_source_cost_probe -- --ignored --nocapture` on a 64×64, 8-sample
frame with a rectangular window light and an emitting face over a floor, uniform dust (density
0.5 1/m, band depth 0, falloff 50 m), best of three after one warmup: volume off 97.9 ms, volume
on 164.5 ms, **+68.0 %** (two new sources, eight penumbra visibility taps per sample). The GPU
volume cost probe remains the Y72/Y76 probe (`volume_cost_probe_reports_overhead_against_volume_off`,
budget ≤20 % preview / ≤25 % final); GPU suites are paused by ADR 0417 in this stream, so the new
GPU source cost and the energy/runtime of the opt-in GPU parity test
`dust_sources_match_between_gpu_and_cpu_and_respect_gates` are left for the primary's unpaused
run. CPU tests (`cpu::tests::dust_scatters_*`) cover area, emitting face, uniform environment, sky
dome and HDRI scattering plus their gates and off identity; `device_tests` carries the opt-in GPU
CPU-parity and gate test; `ui::settings` covers the workspace round trip; the model/engine/card
tests cover `volume_scatter` persistence and undo.
