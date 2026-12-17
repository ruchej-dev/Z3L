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

`z3l run` reads a scene, dispatches every line as one batch and one undo entry, and writes the
result once. A failed line writes nothing. Work on a copy, prove every recipe with a dry run and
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

Build the binary only if it is missing: `cargo build -p app --bin z3l`.
A scene with **no product opened** accepts commands that name their own targets; a part creation
needs an open product (`--product <node>`, or a scene with exactly one product opens by itself).

Read the scene as data before choosing ids: `query node --id <id> --full` gives placement, world
matrix, materials, outline, banding, profiles and machining; `query nodes --missing-material`
lists panels and objects without a render material; `query render_materials` lists library ids.

## 2. One recipe per coherent change

A recipe is JSON Lines: `{"command": <id>, "params": {...}}`, one object per line, blank lines
skipped. Each line is a step; the whole file is one batch, one undo entry and one write.

- Name what a line creates with `"as": "<name>"`, and point at it later with `{"$ref": "<name>"}`
  wherever a command wants an id. A reference resolves as the batch runs; the saved scene holds
  ids, never `$ref`.
- The step keys are `command`, `params` and `as`; any other key is refused.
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

The original `owner.z3l` is never the `--out`; the last recipe's output is the finished copy.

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

For a concrete shape, `target/debug/z3l command <id> --example` prints a minimal parameter object
with its unit names and a sentence (`z3l commands --examples` prints every example). `z3l run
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

## 6. Layer recipes for repeated looks

Keep stage recipes under a scratch folder (`work/` or the session's studio folder) and keep every
intermediate `.z3l` until the look is accepted. A repeated look is then a replay: materials recipe
→ lights recipe → camera recipe → render flags, or one combined recipe applied to a fresh copy of
the original. Record the chain, the final scene path and the final picture path in the session
note; never rely on a temporary script whose numbering exists only in the shell history.

## 7. Plan and owner rules

- The plan is written with `cargo xtask task` verbs only (`cargo xtask task step`, `cargo xtask task
  note`, `cargo xtask task close`); never edit `plan/` by hand. In a declared stream checkout the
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
