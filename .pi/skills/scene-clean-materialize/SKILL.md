---
name: scene-clean-materialize
description: "Audit an imported or messy Z3L scene and turn it into a presentable one: remove garbage path segments, micro triangles and degenerate plane pieces, keep useful props, assign render materials to panels and objects, add room walls, window, floor, ceiling, camera and lights through headless recipes, then verify the picture. Use when a scene has import leftovers, missing materials or no presentation setup."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: scene-clean-materialize
---

# Clean an imported scene and give it materials and a room

## Execution contract — read before cleaning

1. Work on a copy. First inventory and validate the scene; never classify or delete nodes by name alone.
2. Build a candidate table from geometry, dimensions, bounds, node kind and relationships. Treat every threshold in this skill as a review heuristic, not an automatic deletion rule.
3. Keep uncertain or useful-looking props. Ask before deleting ambiguous geometry, connected nodes, or anything that may be manufacturing data.
4. Separate cleanup, material assignment and room staging into distinct recipes so each batch is reversible and diagnosable.
5. Dry-run each batch; then validate, diff and render the complete scene. Do not use a filtered render or `--only` as the sole proof.

A scene that comes from an importer can contain thousands of nodes that are not furniture: path
segments, one-triangle shards, zero-thickness planes and degenerate extrusions. The editor must keep
the useful objects (appliances, chairs, tableware, handles, plants) and give every visible surface a
material. Work on a copy first, dry-run every recipe, and deliver a new scene file once the rendered
picture is right. Never overwrite the original without explicit approval. Recipe mechanics live in `headless-recipe-workflow`, staging in
`render-photo-staging`, geometry diagnosis in `visual-render-check`.

## 1. Protect and inspect

Copy the scene before touching it; nothing in the repository is the source of truth for a personal
scene. Read it through the read-only doors:

```sh
target/debug/z3l validate <scene.z3l>
target/debug/z3l query <scene.z3l> tree
target/debug/z3l query <scene.z3l> diagnostics
target/debug/z3l query <scene.z3l> materials
target/debug/z3l query <scene.z3l> render_materials --compact
target/debug/z3l query <scene.z3l> nodes --limit 1000 --jsonl
```

The scene file is a container: the envelope is `scene.json` next to `assets/<sha256>` blobs. For a
large scene, build a node table with: id, top-level group id, kind, geometry kind, local mesh size,
vertex/face count, world bounds and material. `query node --id <id> --full` gives one node's
placement, world matrix, outline segments, banding, profiles, machining and materials; `query
bounds --id <id>` gives its box; `z3l scene diff <a.z3l> <b.z3l> --compact` shows what a recipe
changed. Counts and sizes matter more than names because most imported objects are called `Part N`.

## 2. Separate garbage from props

Flag these as candidates, not an automatic deletion list. For each id record geometry, bounds,
relationships, reason and keep/delete verdict; confirm uncertain cases with the owner:

- `closed` path objects (one or more line segments) — the overwhelming majority of import noise;
- asset meshes whose local bounding box has a side under 5 mm, whose mesh has four or fewer
  vertices, or whose thickness is under 0.05 mm and whose largest side is under 20 mm — micro
  triangles and sheet fragments;
- constructive features whose extrusion height is under 2 mm, one path side is under 2 mm, or whose
  whole path is under 5 mm;
- obviously duplicate old wall or cornice panels that overlap coplanar with a wall or cabinet face.

Keep large and medium meshes: fridges, chairs, tables, the sink, cooktop, hood, dish racks,
utensils, bottles, plants, handles and hinges. Check isolated renders of suspicious top-level groups
when the geometry is not obvious; a useful prop is worth one extra look.

After reviewing only confirmed garbage, delete with one `node.delete.many` step listing the selected ids, so the whole cleanup is one undo
entry and the document never passes through a half-deleted state.

## 3. Geometry is identity, names are not

Names from an importer — especially K3-derived names — can be false: K3 itself had a naming bug,
and the kitchen copy carried a 38 mm worktop rectangle named `Карниз` and a contour worktop named
`Цоколь`, while another node wore «Группа крепежа Саморез 4.0x16». Never classify a node by its
name alone.

- Look up geometry first: `query node --id <id> --full` gives the outline kind (rectangle vs
  contour ring), nominal size/thickness, vertex/face counts when present and world bounds;
  `query nodes --kind panel --jsonl --fields
  id,name,local_size_mm,world_min_mm,world_max_mm,render_material` lets you filter by size and
  bounds.
- Cross-check the name against the geometry and the furniture class; a side panel that is a
  fastener group, or a countertop that is a thin plane, keeps its geometry-derived identity in your
  notes. The import task I8 handles false K3 names with a geometry-derived identity and a source
  alias; do not silently rename unrelated nodes during cleanup.
- A node's card in the editor also shows its kind/identity; if a name is the only thing misleading
  the owner, record it in the session note rather than guessing.

## 4. Units before any recipe

Recipes mix two units by design: read `headless-recipe-workflow` and its unit table before writing
one. The traps measured in the kitchen audit:

- `node.placement.set` `placement.translation` is **millimetres** float; a panel's nominal size and
  most Length fields (contour points, machining depths, profile radii, lens lengths, light sizes,
  aim targets) are **micrometres** integers.
- `camera.aim.set` / `light.aim.set` target and `look_at` are world points in micrometres; a
  camera placed with micrometres lands kilometres away and renders black.
- `camera.projection.set` `fov_y` and bevel/contour angles are **millidegrees** (`44000` = 44°).
- `material` in `panel.create` is a catalogue `ItemId` string that must exist in the session
  (query `materials` and pick a real sheet; `1-1` is not guaranteed); `node.material.set`
  `material` is the render library's integer id, not a catalogue id.

## 5. Assign materials and texture direction

Material ids are the render library's numbers, not catalogue `ItemId`s:

- read the workshop library beside the settings file for its records (for example the EGGER decor
  records) and use the standard embedded set for the rest; the standard names live in
  `crates/materials/assets/standard/library.json`;
- panels usually want one consistent body/front/back/countertop scheme: bodies and shelves one wood,
  fronts another, back panels a lighter one, countertops and the table top a darker one, cornices and
  plinths a trim colour;
- a real band wears its own catalogue appearance (base/finish) or neutral fallback, not the panel
  colour; see `app/src/scene_build.rs`, `.pi/skills/material-authoring/SKILL.md` §7. Use the catalogue
  band id in `panel.edge_banding.set` only when that record exists;
- objects: cooktop black metal, sink white ceramic with nickel/steel tap, hood and pot/pan aluminium,
  dish rack aluminium with glass/white plates, handles brass or nickel, hinges and slides nickel,
  fridge and chairs white plastic or matte paint, fruit and tableware varied standard colours,
  bottles and jars glass/plastic colours;
- verify catalogue ids before `panel.create`; query `materials` and pick a real 16 mm sheet id for
  walls, floor and ceiling, then assign the visible render material with `node.material.set`.

Texture direction and fibre axis (U183/U185): a material record names the fibre axis of its decor
picture (`width` for square standard wood, `height` for a portrait EGGER scan); a panel can set
`node.decor_direction.set` to `along_length` (local +X, 0°), `along_width` (local +Y, 90°) or
`{"angle": <millidegrees>}`; `null` clears back to the record default. A portrait EGGER picture with
`along_length` gives vertical grain on an upright door; `along_width` puts it along the door's
width. Do not apply a global 90° rotation — it breaks wallpaper stripes and square wood. Fix grain
direction before judging the light or roughness.

Generate one recipe JSONL in a scratch folder with `node.material.set` for every surviving panel and
object. Use `as`/`$ref` for new nodes. Dry-run the recipe, then apply it, capturing stdout and stderr
and the exit code.

## 6. Build the room, camera and lights

- Room: add back and side walls behind the cabinets with a 1 mm gap from cabinet backs, floor under
  the furniture and a ceiling above everything. Keep camera-side walls out (or otherwise hidden): a
  hidden flag is session state and does not travel in the scene file, while an omitted near wall is
  a permanent cutaway that keeps the interior visible.
- Avoid coplanar contacts: a wall face exactly on a cabinet back face, or a countertop face exactly on
  a cabinet top, renders as black noise in the tracer. Offset walls by about 1 mm and split a wall
  into four panels around a window opening rather than cutting a hole in one panel.
- Window: four plastic frame bars inside the opening, glass a little oversized so its edges sit
  inside the frame rather than coplanar with it, and an area light at the opening aimed into the room.
- Camera: `camera.create` with a placement whose local `-Z` points at the kitchen and `+Y` up, then
  `scene.active_camera.set`. Keep the eye below the ceiling and on the open side of the cutaway.
  Aim with `camera.aim.set` (target in micrometres), set projection/lens with
  `camera.projection.set`/`camera.lens.set`; see `render-photo-staging`.
- Lights: one sun for the key, one area light at the window, one fill area light from the open side,
  and one or two warm point lights under the ceiling. Remember an area light emits along its local
  `-Z`; the sun's local `+Z` is the direction from the surface towards the sun.
- `panel.create` builds a box from the catalogue material's thickness; use a quaternion rotation to
  stand a panel up (local X/Y/Z are length, width, thickness). Check the actual thickness rather than
  assuming a round number.

## 7. End treatments and profiles (K3 note)

K3's «Торцевые обработки» and operation 25 define end treatments: types groove, chamfer and
roundover, with roundover top radius rT at face A and bottom radius rB at face F, a thickness-shift
coefficient, signed offset and length along the end, a contour/insert/outgrowth target, and finish
sections 1..12. Our model carries `panel.edge_profile.set` (top/bottom radii, `shift`, `offset`,
`length`, `finish`, target: edge, whole contour or cutout) — all lengths micrometres, angles
millidegrees; see `panel-geometry-feature` and its kernel envelope before adding a new shape.

- A profile on a banded edge trims the banding record on that source in the same revision; adding a
  band back on a profiled edge is refused by name. Clear the band first if a recipe complains, or
  let the profile command trim it (one undo entry restores both).
- Whole-contour profiles on contour rings evaluate in the current build; cutout/insert targets are
  recorded and exported but refused at evaluation (`ProfileTargetUnsupported`), and a profile that
  the kernel cannot build must be refused before saving, not discovered at render.
- Never guess a radius or a K3 numeric field: measure the panel thickness and profile bounds, check
  the wiki corpus with `cargo xtask k3` when the domain meaning is unclear, and record the decision.

## 8. Verify and deliver the new scene

Apply the recipe to the copy, render with `z3l render ... --camera scene` (see
`visual-render-check`), and look at the picture. Check: no path noise, no black coplanar patches, all
useful props still present, materials distinct, grain direction right, walls/window/floor/ceiling
visible, camera framed on the room. Validate before trusting the PNG (`z3l validate <scene.z3l>`
exits 0 with no geometry failures), capture stdout and stderr, and do not use `--only` as the sole
verification. Deliver the verified copy and keep the original untouched. Replacement needs explicit owner
approval and a preserved backup.

## Failure modes to expect

- An all-or-nothing recipe refuses one step and writes nothing: read the reported line and fix that
  step; fix and dry-run the complete batch again; do not bypass the failed step.
- `node.material.set` refuses a container: assign to the panel or object inside the container.
- Deleting an old panel that connections name may need its joints removed first; test with dry-run.
- A scene with no authored camera falls back to the fit view; an authored camera only becomes active
  after `scene.active_camera.set`.
- A hidden wall is not saved; use omission or geometry for a persistent cutaway.
- A false K3 name or a missing panel is a geometry/identity problem, not a materials problem; check
  geometry before trusting the name.
