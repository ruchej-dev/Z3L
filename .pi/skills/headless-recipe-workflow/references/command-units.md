# Command units and recipe shape

Read the exact schema before writing a recipe:
`target/debug/z3l commands --json` prints one JSON array with every command id and its JSON Schema;
physical fields with unit annotations are described there. `target/debug/z3l command <id>` shows the schema.
`--example` is optional (only curated ids have one); `z3l commands --examples` lists those examples. `target/debug/z3l guide` prints the domain's unit rule and the aiming convention.
`z3l run --dry-run` echoes each parsed parameter with its unit and refuses a value past the scene's
1 km physical bound naming both millimetres and micrometres.

## The one rule

- **Lengths in the document** (`Length`) are integer **micrometres**: panel nominal size, contour
  points and radii, machining depth/offset/width, profile radii/offset/length, light face sizes,
  camera lens aperture and focus, orthographic height.
- **Placements** (`Placement`) are **millimetres**, floating point, for the `translation` array;
  the `rotation` is a unit quaternion `[x, y, z, w]` (identity `[0, 0, 0, 1]`), never scale or
  shear.
- **Angles** (`Degrees`) are integer **millidegrees**: `45000` = 45°, `44000` = 44°.
- **World aim targets** (`camera.aim.set`, `light.aim.set`, `camera.create`/`light.create`
  `look_at`) are world points in **micrometres**.
- **Identifiers**: document nodes are integer `Id`s; catalogue items are composite strings like
  `712-34`; render-material slots are the render library's integer ids, not catalogue `ItemId`s.

## Measured table

| Command | Field | Unit |
|---|---|---|
| `node.placement.set` | `placement.translation` | millimetres float |
| `node.placement.set` | `placement.rotation` | unit quaternion |
| `panel.create` | `placement.translation` | millimetres float |
| `panel.create` / `panel.resize` | `nominal_size.length`, `nominal_size.width` | micrometres |
| `panel.create` | `placement.rotation` | unit quaternion |
| `panel.outline.set` | contour point `start`/`end`/`center` | micrometres |
| `panel.outline.set` | arc `radius` | micrometres |
| `panel.outline.set` | arc `start_angle`/`sweep` | millidegrees |
| `panel.bevel.set` | `angle` | millidegrees |
| `panel.edge_profile.set` | `top_radius`, `bottom_radius`, `offset`, `length` | micrometres |
| `panel.machining.add` | depth, offset, width, rect x/y/width/height | micrometres |
| `camera.create` / `light.create` | `placement.translation` | millimetres float |
| `camera.create` / `light.create` | `look_at` | micrometres |
| `camera.aim.set` / `light.aim.set` | `target` | micrometres |
| `camera.projection.set` | perspective `fov_y` | millidegrees |
| `camera.projection.set` | orthographic `height` | micrometres |
| `camera.lens.set` | `aperture`, `focus`, `sensor_height` | micrometres |
| `light.params.set` | `size.width`, `size.height` | micrometres |
| `light.params.set` | `intensity` | sun multiplier, or watts for point/area |
| `light.rig.create` | `centre` | micrometres |
| `node.contact.place` | `plane`, `target_plane`; `slide`, `spin` | plane ids; micrometres pair; millidegrees |
| `node.decor_direction.set` | `along_length`, `along_width`, `{"angle": …}` | millidegrees for the angle |
| `node.material.set_many` | selector `bounds.min/max`, `size_under` | micrometres (world box / local largest side) |
| `node.material.set_many` | `material`, `finish` | render library ids, not catalogue `ItemId`s |
| `panel.edge_banding.set_many` | `material`, `edges` | catalogue `ItemId` string; `{"kind":"all"|"existing"}` or `{"kind":"edge","edge":1..4}` |
| `panel.edge_banding.set` | `panel`, `edge`, `material`, `included_in_size` | edge id 1..4, catalogue `ItemId` |

## Recipe shape

```jsonl
{"command":"panel.create","params":{"parent":1,"name":"Shelf","class":101100,"material":"1-7897","nominal_size":{"length":600000,"width":300000},"placement":{"translation":[0,0,300],"rotation":[0,0,0,1]}},"as":"shelf"}
{"command":"panel.edge_profile.set","params":{"panel":{"$ref":"shelf"},"target":{"kind":"edge","source":{"kind":"rect","edge":1}},"profile":{"kind":"roundover","top_radius":3000,"bottom_radius":0}}}
{"command":"node.material.set","params":{"node":{"$ref":"shelf"},"material":1000033}}
```

- `"as"` names what the line creates; a later line writes `{"$ref": "<name>"}` where a command
  wants an id. The saved scene holds concrete ids, never references.
- The material id in `panel.create` must be a sheet record of the session catalogue: query
  `target/debug/z3l query <scene.z3l> materials` and pick a real one (`1-7897` is one starter
  chipboard; `1-1` is not guaranteed to exist and a dry run refuses it by name).
- Command keys are `command`, optional `params`, optional `as`; blank lines are skipped. A separate
  scene-local material record step has only the `material` key; see `app/src/cli/recipe.rs`.
- Command steps form one batch; material records are folded into the scene before one write. A refusal reports the
  line number and the command's sentence and writes nothing.

## Run flags

```sh
target/debug/z3l run <scene.z3l> --commands <recipe.jsonl> [--out <scene>] \
  [--product <node>] [--dry-run] [--no-check]
```

- `--out <scene>` writes the result there instead of over the input; always point it at a new
  copy, never the owner's file.
- `--product <node>` opens the piece the recipe builds in; a scene with exactly one product opens
  it by itself.
- `--dry-run` dispatches every command, checks parameters **and** the resulting geometry, and
  writes nothing.
- `--no-check` skips the geometry check; do not use it to hide a failure.
- Capture stdout and stderr separately and check the exit code: a geometry refusal prints to
  stderr and exits nonzero even though the command line itself parsed.

## Validate and verify

```sh
target/debug/z3l validate <scene.z3l>          # every panel/object/instance through the kernel
target/debug/z3l validate <scene.z3l> --json   # same report on stdout, still nonzero on failure
target/debug/z3l inspect <scene.z3l> --geometry
target/debug/z3l scene diff <a.z3l> <b.z3l> --compact
```

`validate` (aliased `eval`) counts checked nodes and lists node id plus failure sentence; exit 0
means no geometry failures. A recipe's own dry run already runs this check on the would-be result.
