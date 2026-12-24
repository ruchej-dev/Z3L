---
name: material-library
description: "Operate Z3L's render-material library and assets: create Surface and Light materials, bind textures, emboss presets and custom patterns, manage folders and textures, connect external libraries, and save or import library packages through the shared CLI and MCP surface. Use when creating a material asset or managing a library rather than tuning one look."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: material-library
---

# Work a material library

## Execution contract — read before library mutation

1. Decide whether the task changes appearance values (`material-authoring`) or library lifecycle/assets (this skill). Avoid duplicating the other workflow.
2. Inspect the target record, kind, library ownership and read-only status before mutation. Never edit JSON or texture files directly.
3. Use the narrowest supported operation and `dry_run` for every mutation. Do not assume ids, names, folder paths or CLI flags from examples.
4. After mutation, re-read the record and verify the referenced texture/base/finish exists. For package import/export, verify the resulting package and library listing.
5. Ask before deleting an in-use texture/material, replacing shared content, disconnecting a library or changing ownership.

The workshop library is `library.json` beside `settings.json`, with its pictures under `textures/`;
the material window, the CLI and the MCP `materials` tool share one operation layer
(`crates/materials/src/ops.rs`). Never edit `library.json`, `libraries.json` or `textures/` directly:
every write validates the whole library, keeps the replaced file byte for byte as a backup, logs the
write and returns the same JSON report on every door. For the physical numbers and look tuning see
`.pi/skills/material-authoring/SKILL.md` and its
`.pi/skills/material-authoring/references/values.md` and `.pi/skills/material-authoring/references/recipes.md`.

## 1. Pick the door

- **CLI:** `z3l materials <command>` with `--dry-run` on every mutation. The same commands are listed
  by `z3l --help`.
- **MCP:** the `materials` tool takes one request whose `action` names the operation; `list`,
  `libraries`, `textures` and `read` write nothing; `preview` returns a PNG block. A node wears a
  record by dispatching `node.material.set` through `command_run`; this tool never edits the scene.
- **Window:** the Render place's Materials window (`Render → Materials window`), for the same acts
  by hand; its Textures tab holds **Generate texture…** and its Procedural tab the emboss relief
  maps.
- **Assistant:** when attached to a window, call `ui_open` with `{"surface":"materials"}` to open or
  focus the Materials window as view state (no revision, no undo); `render` and `settings` open the
  Render place and Settings. A process with no window attached refuses `ui_open`: then explain the
  interface path and offer the same work through the `materials` tool.

Read before writing: `materials list --name oak`, `materials read <id>`, `materials libraries`,
`materials textures`. Then act with the narrowest request and verify with `read`, `list`,
`query <scene> render_materials` or a `render` picture.

## 2. Create a Surface or Light

The kind is chosen at creation and is immutable; a wrong-kind channel is refused naming the record.

```sh
z3l materials create --kind surface --name "Oak 18" --id 40 --group Wood \
  --colour 0.55,0.38,0.20 --roughness 0.55 --specular 0.4 --dry-run
z3l materials create --kind light --name "Warm 3000K" --id 41 \
  --light-temperature 3000 --light-intensity 6 --light-spread 0.2 --dry-run
```

In MCP the same request is
`{"action":"create","kind":"surface","name":"Oak 18","id":40,"group":"Wood","edit":{...},"dry_run":true}`.
An omitted `id` takes the next free workshop id under 1,000,000; the standard range starts at
1,000,000 and external ranges are reserved by their connections. The name is unique in the
workshop library (case-insensitive); a duplicate is refused with the name. `dry_run` returns the
would-be record with `nothing_written: true`.

Default Surface: `colour [0.6,0.6,0.6]`, roughness 1, metallic 0, ior 1.5, transmission 0, absorption
0, specular 0, emission off, sheen 0, bump 0, no decor/coat/emboss. Default Light: warm white
`[1,0.9,0.75]` at intensity 5. Every channel can be set in the same `create` request.

## 3. Edit every rendered channel

`z3l materials edit <id>` (alias `set`) changes only the channels named and keeps the rest.

| Area | CLI flags | MCP `edit` fields |
|---|---|---|
| Base | `--colour r,g,b --roughness f --metallic f --ior f --specular f --bump f` | `colour`, `roughness`, `metallic`, `ior`, `specular`, `bump` (full MaterialEdit in `crates/materials/src/edit.rs`) |
| Glass | `--transmission f --absorption r,g,b` | `transmission`, `absorption` |
| Emission/sheen | `--emission r,g,b --emission-strength f --sheen f --sheen-roughness f --sheen-tint r,g,b` | same names |
| Coat | `--coat 0..1 --finish 0..100 --coat-ior 1..4 --coat-tint r,g,b --clear-coat` | `coat_weight`, `coat_gloss`, `coat_ior`, `coat_tint`, `clear_coat` |
| Decor | `--decor-picture textures/x.png --decor-width-mm f --decor-height-mm f --decor-offset-mm x,y --decor-angle deg --decor-projection planar|box --fibre-axis width|height --clear-decor` | `decor { picture,width,height,offset,direction,projection,fibre }`, `fibre_axis`, `clear_decor` |
| Normal map | `--normal-picture textures/n.png --normal-strength 0..2 --clear-normal` | `normal { picture,strength,width,height,offset,direction,projection }`, `clear_normal` |
| Roughness noise | `--roughness-noise-pattern fine|brushed|grain|pores|cloud --roughness-noise-strength 0..1 --roughness-noise-scale-mm f --clear-roughness-noise` | `roughness_noise { pattern,strength,scale }`, `clear_roughness_noise` |
| Emboss | `--emboss st10 --emboss-length-mm f --emboss-width-mm f --emboss-depth-mm 0..2 --emboss-grain-angle deg --emboss-seed n --emboss-roughness 0..1 --emboss-contrast 0..1 --emboss-copy-to-custom --emboss-custom <json|file> --clear-emboss` | `emboss { preset,custom,copy_to_custom,length,width,depth,grain_angle,seed,roughness,contrast }`, `clear_emboss` |
| Light | `--light-colour r,g,b | --light-temperature 1700..25000 --light-intensity 0..1000 --light-mask textures/m.png --light-spread 0..1 --light-near-start-mm 0..10000 --light-near-end-mm 0..10000 --light-two-sided true|false` | `light { colour,temperature,intensity,mask,spread,near_fade,two_sided }` |

`--group <path>` files the record under a folder (`""` clears it); `--name` renames it. Lengths in
CLI flags are millimetres; in MCP JSON they are `units::Length` integer micrometres (`width: 600000`)
and angles are millidegrees (`grain_angle: 90000`) — read a field's schema before sending it.
On a Light, `--emission` and `--emission-strength` are accepted as aliases for its colour and
intensity when the `light` block does not name them; colour and temperature are refused together.
The ranges are the crate's own: colour/tint/sheen/transmission/specular/bump/roughness 0..1, ior
1..4, absorption 0..4096 per mm, emission strength/intensity 0..1000, normal strength 0..2,
temperature 1700..25000 K, near fade 0..10 m with start before end, emboss board length and width 10 mm..6 m each, depth
0..2 mm. Out-of-range values name the field and the range and write nothing.

## 4. Emboss presets and custom patterns

A Surface can carry one procedural emboss (`Emboss`): a built-in EGGER-like preset (`pg`, `hg`, `pm`,
`sm`, `st2`, `st15`, `st9`, `st10`, `st12`, `st22`, `st28`, `st29`, `st38`, `st37`, `st33`, `st36`)
or a custom row of raw generator settings (`EmbossSettings`: band/fibre/pore/crack/knot weights and
lengths on a 240 mm reference tile, plus `length`, `width`, `depth`, `grain_angle`, `seed`,
`roughness`, `contrast`). Start from a preset, tune `length`/`width`/`depth`/`roughness`/`contrast`,
or copy it to a custom row and edit the generator fields:

```sh
z3l materials edit 40 --emboss st22 --emboss-length-mm 2800 --emboss-width-mm 1300 --emboss-depth-mm 0.24
z3l materials edit 40 --emboss-copy-to-custom --emboss-roughness 0.52
# or supply a full custom row from JSON or a file:
z3l materials edit 40 --emboss-custom '{"bands":44,"fine":112,"warp":0.17,"band":0.2,"pores":65}'
```

A Light refuses an emboss (it emits and does not shade). `--clear-emboss` removes it. Pattern cells
are physical millimetres at the 240 mm reference tile's scale, so a 2800 × 1300 mm emboss matches
an EGGER 1300 × 2800 mm decor scan's grain spacing. See `docs/design/emboss.md` for the presets and
calibration.

## 5. Textures and folders

Textures are PNG files under `textures/` named by records relative to the library; the slot decides
sRGB versus linear decoding, not the asset. The workspace is the only editable library.

```sh
z3l materials folder create Wood/Veneer
z3l materials folder rename Wood/Veneer Wood/Board
z3l materials texture import scan.png --as wood/oak.png
z3l materials texture replace textures/wood/oak.png newer.png
z3l materials texture rename textures/wood/oak.png tiles/oak.png
z3l materials texture duplicate textures/tiles/oak.png
z3l materials texture delete textures/tiles/oak-copy.png
z3l materials textures --name oak
```

Importing copies a valid PNG and refuses to overwrite an existing path (use `replace`); replacing and
deleting keep the old picture as a `.bak` sibling; deleting refuses while any record still names the
file; renaming/moving rewrites every workspace record and refuses when a standard or external record
shares the path. `--as` accepts a bare name or `folder/name.png` (`.png` is added when absent). A
record may name a picture in its decor, normal or emission-mask slot; every one is validated and
travels in a package.

Procedural decors go through the same layer: `z3l materials texture generate --family wood
--tile-width-mm 600 --tile-height-mm 2800 --as wood/oak-generated.png --material 40` (or MCP
`{"action":"texture_generate","settings":{"family":"wood",...},"material":40}`). In the window the
path is Render → Materials window → Textures tab → Generate texture…, with the Procedural tab for
emboss relief maps. `--material` attaches the tile as that Surface's decor in one validated request;
run `--dry-run` first, check the family ranges in `material-authoring` §4, and verify with `read` or
a small render.

## 6. Libraries, packages and overrides

```sh
z3l materials libraries
z3l materials library connect ../shared-library --name "Shared"
z3l materials library disconnect Shared
z3l materials library rename "Shared" "Shop library"
z3l materials package save ../exported-library
z3l materials package export ../look.zip
z3l materials package import ../look.zip --name "Imported"
z3l materials package connect ../exported-library
```

An external library is read-only; editing its record is refused naming its file. Save-as writes a
self-contained folder (`library.json` + referenced `textures/`), export packs the same bytes into a
stored ZIP, import extracts under `imported/<stem>` and connects it read-only; a target that already
holds a library or archive is refused. Deleting a workspace record leaves node references intact and
the material window marks the missing id; editing a standard record saves a workspace override under
its id, `override_standard` copies one explicitly, and `reset_standard` removes the override and
restores the embedded record. `upgrade` / `materials upgrade` converts an older schema only after
backing up the old file as a versioned `.bak` sibling.

## 7. Assign, preview and verify

Assign a library record to one node through the engine command (never by writing the document):

```jsonl
{"command":"node.material.set","params":{"node":7,"material":40}}
```

`node.material.set_many` assigns a matched set using a selector (not an implicit UI selection); `query <scene.z3l> render_materials` reads the
merged library with every channel and the library origin. Trace one material swatch with
`z3l materials preview <id> --out look.png` or MCP `{"action":"preview","id":40,"width":360,"height":250}`;
the picture uses the same preview scene the material window draws. A refused preview names the
missing picture, model or record. Validate a headless material recipe with `--dry-run` first, then
run it without, confirm the backup path in the report, and inspect the result in a small render with
`.pi/skills/visual-render-check/SKILL.md`.

## 8. Safe checklist

- Never write `library.json`, `libraries.json` or `textures/` directly; every mutation goes through
  the CLI, the MCP tool or the window's shared layer.
- Run `--dry-run` / `dry_run: true` on a new recipe before its real run.
- Name a record by a stable id when a later step or a node references it; do not rely on the next
  free id after other work.
- A missing picture, duplicate name, wrong-kind channel or read-only library writes nothing and
  makes no backup; fix the named field and repeat.
- After a real write, confirm any backup reported for replaced bytes and that `read` shows what landed.
  First creation need not have a previous file to back up.
