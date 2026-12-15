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

A scene that come from an importer can contain thousands of nodes that are not furniture: path
segments, one-triangle shards, zero-thickness planes and degenerate extrusions. The editor must keep
the useful objects (appliances, chairs, tableware, handles, plants) and give every visible surface a
material. Work on a copy first, dry-run every recipe, and change the real file only once the rendered
picture is right.

## 1. Protect and inspect

Copy the scene before touching it; nothing in the repository is the source of truth for a personal
scene. Read it through the read-only doors:

```sh
target/debug/z3l query <scene.z3l> tree
target/debug/z3l query <scene.z3l> parts
target/debug/z3l query <scene.z3l> diagnostics
target/debug/z3l query <scene.z3l> materials
```

The scene file is a container: the envelope is `scene.json` next to `assets/<sha256>` blobs. For a
large scene, extract the envelope in a scratch directory (never edit the original by script) and
build a node table with: id, top-level group id, kind, geometry kind, local mesh size, vertex/face
count and world bounds. Counts and sizes matter more than names because most imported objects are
called `Part N`.

## 2. Separate garbage from props

Delete these, and only these, unless the owner says otherwise:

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

Delete with one `node.delete.many` step listing the selected ids, so the whole cleanup is one undo
entry and the document never passes through a half-deleted state.

## 3. Assign materials

Material ids are the render library's numbers, not catalogue `ItemId`s:

- read the workshop library beside the settings file for its records (for example the EGGER decor
  records) and use the standard embedded set for the rest; the standard names live in
  `crates/materials/assets/standard/library.json`;
- panels usually want one consistent body/front/back/countertop scheme: bodies and shelves one wood,
  fronts another, back panels a lighter one, countertops and the table top a darker one, cornices and
  plinths a trim colour;
- a band drawn on a panel shares its panel's surface, so assigning the panel covers its edges in the
  render; keep `panel.edge_banding.set` for catalogue edge banding when the record exists in the
  session catalogue;
- objects: cooktop black metal, sink white ceramic with nickel/steel tap, hood and pot/pan aluminium,
  dish rack aluminium with glass/white plates, handles brass or nickel, hinges and slides nickel,
  fridge and chairs white plastic or matte paint, fruit and tableware varied standard colours,
  bottles and jars glass/plastic colours;
- verify catalogue ids before `panel.create`: the default catalogue is the build's starter package
  and ids such as `1-2` may not exist; query `materials` and pick a real 16 mm sheet id for walls,
  floor and ceiling, then assign the visible render material with `node.material.set`.

Generate one recipe JSONL in a scratch folder with `node.material.set` for every surviving panel and
object. Use `as`/`$ref` for new nodes. Dry-run the recipe, then apply it.

## 4. Build the room, camera and lights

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
- Lights: one sun for the key, one area light at the window, one fill area light from the open side,
  and one or two warm point lights under the ceiling. Remember arena light emits along its local
  `-Z`; the sun's local `+Z` is the direction from the surface towards the sun.
- `panel.create` builds a box from the catalogue material's thickness; use a quaternion rotation to
  stand a panel up (local X/Y/Z are length, width, thickness). Check the actual thickness rather than
  assuming a round number.

## 5. Verify before changing the real scene

Apply the recipe to the copy, render with `z3l render ... --camera scene` (see
`visual-render-check`), and look at the picture. Check: no path noise, no black coplanar patches, all
useful props still present, materials distinct, walls/window/floor/ceiling visible, camera framed on
the room. Only then write the edited copy over the owner's file (keeping the backup in a scratch
folder) and open it.

## Failure modes to expect

- An all-or-nothing recipe refuses one step and writes nothing: read the reported line and fix that
  step; never split the edit into partial writes.
- `node.material.set` refuses a container: assign to the panel or object inside the container.
- Deleting an old panel that connections name may need its joints removed first; test with dry-run.
- A scene with no authored camera falls back to the fit view; an authored camera only becomes active
  after `scene.active_camera.set`.
- A hidden wall is not saved; use omission or geometry for a persistent cutaway.
