---
name: headless-recipe-workflow
description: "Run safe and fast Z3L headless recipes on a scene: copy the owner's file, inspect and validate with queries, write one JSONL recipe per coherent change, check per-command units, dry-run, write a new output, verify geometry and stderr, layer recipes for repeated looks, and record the final recipe and paths. Use before editing any scene from the command line, running z3l run, or verifying a headless result."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: headless-recipe-workflow
---

# A recipe is a checked edit, not a script

## Execution contract — read before running a recipe

1. Protect the source: copy it, record the input path, and never use the owner's file as `--out`.
2. Discover the live schema with `z3l commands --json`, `z3l command <id>` and `z3l guide`. Use `--example` only if a curated example exists; no example is not a missing command.
3. For every physical field, verify its unit from the live schema. Do not infer units from a neighbouring field or convert all values uniformly.
4. Make one small, coherent JSONL batch. Dry-run it; if any step refuses, change nothing and fix the named step on the copy.
5. Apply to a new output, capture stdout, stderr and exit code, then validate, diff and inspect a render. Never claim success from file existence alone.
6. Preserve intermediate files and exact recipe/settings. Ask before destructive cleanup, overwriting, or changing uncertain domain semantics.

`z3l run` reads a scene, dispatches command lines as one batch/undo entry, folds scene-local
material records into the scene section and writes once. A failed line writes nothing. Work on a copy, prove every recipe with a dry run and
the geometry check, and never leave the owner's original changed.

## 1. Copy and inspect before editing

```sh
cp <owner.z3l> work/copy-01.z3l
target/debug/z3l validate work/copy-01.z3l
target/debug/z3l query work/copy-01.z3l tree
target/debug/z3l query work/copy-01.z3l nodes --limit 40 --jsonl
target/debug/z3l query work/copy-01.z3l diagnostics
target/debug/z3l query work/copy-01.z3l parts
target/debug/z3l scene info work/copy-01.z3l --compact
```

Check `target/debug/z3l --version`; build with `cargo build -p app --bin z3l` if missing or stale.
A scene with **no product opened** accepts commands that name their own targets; a part creation
needs an open product (`--product <node>`, or a scene with exactly one product opens by itself).

Read the scene as data before choosing ids: `query node --id <id> --full` gives placement, world
matrix, materials, outline, banding, profiles and machining; `query nodes --missing-material`
lists panels and objects without a render material; `query render_materials` lists library ids.

## 2. One recipe per coherent change

A recipe is JSON Lines: `{"command": <id>, "params": {...}}`, one object per line, blank lines
skipped. Command steps run as one batch; the resulting scene is written once.

- Name what a line creates with `"as": "<name>"`, and point at it later with `{"$ref": "<name>"}`
  wherever a command wants an id. A reference resolves as the batch runs; the saved scene holds
  ids, never `$ref`.
- Command steps allow only `command`, optional `params` and `as`. A separate material step has
  only `material` with a full scene-local library record (U194; `app/src/cli/recipe.rs`), not a workshop write.
- Keep each recipe small and coherent (materials, geometry, lights, camera) so one recipe can be
  re-used and diffed. Chain stages by writing each recipe's output to a new file:

```sh
target/debug/z3l run work/copy-01.z3l --commands work/01-materials.jsonl \
  --out work/copy-02.z3l --dry-run
target/debug/z3l run work/copy-01.z3l --commands work/01-materials.jsonl \
  --out work/copy-02.z3l
target/debug/z3l run work/copy-02.z3l --commands work/02-lights.jsonl \
  --out work/copy-03.z3l
```

The original `owner.z3l` is never the `--out`; the last recipe's output is the finished copy. Confirm each output path is new before applying.

## 3. Check units per command

Every schema field that carries a physical number is annotated with `unit`; read
`target/debug/z3l commands --json` for the exact shape and `target/debug/z3l guide` for the
domain's unit rule. The traps measured in the kitchen session:

| Command / field | Unit |
|---|---|
| `node.placement.set` `placement.translation` | millimetres, float (`[2100, 4600, 1600]`) |
| `node.placement.set` `placement.rotation` | unit quaternion `[x, y, z, w]` |
| `camera.aim.set` / `light.aim.set` `target` | micrometres, integer world point |
| `camera.create` / `light.create` `look_at` | micrometres, integer world point |
| `camera.projection.set` `fov_y` | millidegrees (`44000` = 44°) |
| `camera.lens.set` `aperture`, `focus` | micrometres |
| `light.params.set` `size` | micrometres |
| `panel.create` / `panel.resize` nominal sizes | micrometres, integers |
| `panel.edge_profile.set` radii, `offset`, `length` | micrometres |
| `panel.outline.set` / contour points | micrometres |
| `panel.bevel.set` `angle` | millidegrees |

`node.placement.set` is the classic trap: its translation is **millimetres** while a panel's
nominal size, a contour point, an aim target and a lens length are **micrometres**. A camera
placed with micrometres lands kilometres away and renders black. `references/command-units.md`
has the fuller table and a recipe skeleton.

For a concrete shape, `target/debug/z3l command <id>` prints its schema. Use `--example` for a
curated example when available; `z3l commands --examples` lists the worked examples, not all commands. `z3l run
--dry-run` echoes each parsed parameter with its unit before each step and refuses a value past the
scene's 1 km physical bound with a sentence naming both millimetres and micrometres.

## 4. Dry-run, then write a new output

1. `--dry-run` dispatches every line, checks every parameter and the resulting geometry, and
   writes nothing (`dry run: N steps, revision R, nothing was written`). A refusal names the line
   number and the command's own sentence.
2. Only after the dry run is green, run the same recipe with `--out <new.z3l>`.
3. Capture **both stdout and stderr** and the exit code; a failed build prints its sentence to
   stderr and exits nonzero. Never treat a silent shell line as success:

```sh
target/debug/z3l run work/copy-01.z3l --commands work/02-lights.jsonl \
  --out work/copy-02.z3l > work/run.out 2> work/run.err
echo "exit=$?"
tail -20 work/run.out work/run.err
```

`run` validates the resulting geometry by default, including dry runs (`--no-check` opts out; do
not use it to make a broken recipe pass). When a recipe only reads or you need a lighter check,
`target/debug/z3l validate <scene.z3l>` builds every panel, object and instance and lists failures
with node ids.

## 5. Verify the result

- `target/debug/z3l validate <finished.z3l>` exits 0 with `no geometry failures`.
- `target/debug/z3l query <finished.z3l> diagnostics` shows the panel problems that remain.
- `target/debug/z3l scene diff work/copy-01.z3l work/copy-02.z3l --compact` shows what the recipe
  actually changed.
- Render a small picture with `z3l render <finished.z3l> --out <png> --size 800x550 --samples 8
  --camera scene` and look at it (see `render-photo-staging`). Do not take `--only <node>` as the
  sole verification: it frames one subtree and can hide failures elsewhere; it is a diagnostic.
- A geometry failure is fixed in the scene, not hidden by deleting the node from the check.

## 5.1 Material-swap and bulk banding recipes

Two ids must not be confused: `node.material.set` takes a **render library id** (an integer such as
`1000040` from `query <scene> render_materials`), while `panel.edge_banding.set` takes a **catalogue
`ItemId`** (a string such as `1-101` from `query <scene> materials`). The band's own render
appearance is edited on the catalogue record (`z3l catalogue edit <id> --render-material <render-id>
--render-finish <finish-id>`), never through the panel command.

Swap a whole set's material in one command and one undo entry with `node.material.set_many`; its
selector uses the same criteria as the bulk tools (`kind` = `panel|object|container|…`, `geometry`,
`group`, `bounds` min/max in micrometres, `size_under` in micrometres, `material`, `missing_material`,
`name` substring without case). Name at least one criterion and expect a refusal when nothing
matches; containers are skipped.

```jsonl
{"command":"node.material.set_many","params":{"selector":{"kind":"panel","missing_material":true},"material":1000040}}
{"command":"node.material.set_many","params":{"selector":{"group":12,"name":"front"},"material":1000033,"finish":1000061}}
{"command":"node.decor_direction.set","params":{"node":41,"direction":"along_width"}}
```

Replace the banding of a matched panel set with `panel.edge_banding.set_many`, which needs one
selector, a catalogue banding id, `included_in_size`, and an `edges` rule. `all` bands every
rectangle edge, every corner that has a corner feature, or every ring segment of a contour panel;
`existing` replaces only the segments that already carry a band (the usual way to migrate a panel
set to a new banding record without adding bands to bare edges); `edge` bands one rectangle edge id
1..=4 and never a contour ring.

```jsonl
{"command":"panel.edge_banding.set_many","params":{"selector":{"kind":"panel","group":12,"name":"side"},"material":"1-101","included_in_size":true,"edges":{"kind":"existing"}}}
{"command":"panel.edge_banding.set_many","params":{"selector":{"kind":"panel","missing_material":false},"material":"1-101","included_in_size":true,"edges":{"kind":"all"}}}
{"command":"panel.edge_banding.clear","params":{"panel":41,"edge":2}}
```

The bulk banding command validates every matched panel with all its records applied before writing:
a band that would empty a panel's core, or land on a beveled or profiled segment, refuses the whole
command naming the panel and the segment, so nothing is half-banded. Use `z3l query <scene> node
--id <id> --full` to read the current banding and render material, and dry-run both bulk recipes on
a copy before writing the output.

## 6. Layer recipes for repeated looks

Keep stage recipes under a scratch folder (`work/` or the session's studio folder) and keep every
intermediate `.z3l` until the look is accepted. A repeated look is then a replay: materials recipe
→ lights recipe → camera recipe → render flags, or one combined recipe applied to a fresh copy of
the original. Record the chain, the final scene path and the final picture path in the session
note; never rely on a temporary script whose numbering exists only in the shell history.

## 7. Plan and owner rules

- The plan is written with `cargo xtask task` verbs only (`cargo xtask task step`, `cargo xtask task
  note`, `cargo xtask task close`); never edit the task/state files by hand (map and other reference files follow AGENTS.md). In a declared stream checkout the
  task id comes before the flags on `task step`/`task note` (the ownership check reads the first
  argument): `cargo xtask task step J31 --now "..." --resume "..."`.
- Keep `plan/SESSION.<key>.md` true after every meaningful step; a session that dies must not lose
  more than the current sub-step.
- **Ask the owner instead of guessing** when a sentence is ambiguous, a fact the recipe needs is
  missing, or the command schema has no safe shape for what was asked: say what the code measures
  now and offer the two or three plausible shapes with their cost, then wait. A wrong guess costs
  a rework and a second report of the same defect.
- Record what was measured, decided and ruled out in `plan/notes/<ID>.md`; cite the commands and
  paths that were run.

## Links

- `render-photo-staging` — staging lights, camera, exposure and contact sheets for a look.
- `visual-render-check` — diagnosing a rendered or viewport defect (black patches, speckle,
  framing disagreements).
- `scene-clean-materialize` — cleaning import leftovers and assigning materials.
