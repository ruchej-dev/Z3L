---
name: material-authoring
description: "Author, tune and verify a realistic render material in Z3L's material library: choose physically plausible channels for metals, wood, laminate, glass, plastic, paint, wallpaper, stone and fabric, source or generate a decor, set tile scale and fibre axis, add a coat or normal map, and check the result in the 3D preview and a render. Use when creating or editing a material record, fixing an unrealistic look, or judging whether a material window change is physically right."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: material-authoring
---
# Author a realistic material
## Execution contract — read before tuning values

1. First decide whether this task authors one material's appearance or manages library assets; use `material-library` for lifecycle, folders, packages and texture operations.
2. Read the record's kind and current channels. Surface and Light have different schemas; never write a channel to the wrong kind.
3. Treat numeric ranges in references as starting points, not truth for every material. Change one physically meaningful variable at a time and explain the expected visual effect.
4. Do not invent texture provenance or assume a vendor image is licensed. Prefer supplied/licensed scans or the documented procedural generator.
5. Dry-run mutations, save through the shared operation layer, re-read the record and render a real scene preview before declaring the look correct.
Realism comes from plausible numbers before a texture, and from a texture at the right physical scale
before a coat. A material record is the renderer's surface (`crates/materials/src/material.rs`):
a **base** (colour, optional decor picture, roughness, metallic, IOR, transmission, absorption,
specular, emission, sheen, bump, normal map, roughness noise) and at most one **coat** (weight, gloss,
IOR, tint). The workshop library is library.json beside settings.json (platform config directory; see
`app/src/settings_store.rs`) with its pictures under
`textures/`; the embedded standard set is `crates/materials/assets/standard/library.json` and is
edited through workspace overrides in the material window (`crates/ui/src/material_window.rs`).
**Units:** colour, emission, sheen/coat tint and palette stops are **linear RGB 0..1**, not sRGB hex or
0..255; absorption is a separate per-mm coefficient (0..4096), not RGB colour; a white scan is `[1, 1, 1]` and a
mid-grey paint is about `0.21`. Every physical size is `units::Length` (integer micrometres in
JSON/MCP fields; CLI `-mm` flags take millimetres). Tile width and height are the real sheet size,
not a resolution: a 1300 x 2800 mm scan is `1300000` x `2800000` in JSON or
`--decor-width-mm 1300 --decor-height-mm 2800` on the CLI.
Use this skill with `.pi/skills/render-photo-staging/references/material-finish.md` for staging the
picture around the material. The numbers here are physical starting points, not a license to copy a
vendor's texture or a CAD program's UI (AGENTS.md §4.6).

## 1. Start from the material family

Read the family row before touching a field. The full tables are in `references/values.md` and
worked starting points are in `references/recipes.md`.
| Family | First channels | Decor | Usual pitfalls |
|---|---|---|---|
| Metal | `metallic = 1`, `colour` is F0 reflectance, `roughness` 0.12–0.45 | brushed/pitted normal or roughness noise `brushed` | metallic 0.5 looks like grey plastic; colour is not a diffuse paint |
| Wood veneer | `metallic = 0`, `specular` 0.3–0.5, `roughness` 0.45–0.75 | scan with real tile size and fibre axis | wrong tile size stretches grain; wrong fibre axis runs grain across the door |
| Laminate | `metallic = 0`, `roughness` 0.35–0.65, low `bump` | scan 600–1300 x 2800 mm | glossy laminate needs a coat, not roughness 0 |
| Glass | `transmission = 1`, `ior` 1.45–1.52, `roughness` 0–0.2 | none; tint via `absorption` | `colour` alone does not make glass; absorption is per millimetre |
| Plastic / paint | `metallic = 0`, `ior` 1.45–1.55, `roughness` 0.25–0.7 | none or fine noise | specular 0 makes paint dead flat; too low roughness looks wet |
| Wallpaper / fabric | `roughness` 0.75–0.95, `sheen` 0.1–0.4 | tileable pattern at real panel scale | sheen 1 turns cloth into plastic wrap |
| Stone / ceramic | `roughness` 0.25–0.6, `specular` 0.3–0.5 | scan or generated tile; optional normal | too much bump at grazing angles turns noisy |
| Lacquer / varnish | base untouched + `coat` weight 0.5–1, gloss 50–95 | none | putting the shine in base roughness loses the clear layer |

## 2. Measure the decor before saving

1. Find the board sample's real width and height in millimetres. A 1300 x 2800 mm EGGER scan goes in
   MCP `decor.width = 1300000`, `decor.height = 2800000`; a 600 mm tile goes in `600000`.
2. Say which picture axis carries the grain: `fibre = width` for a landscape grain, `fibre = height`
   for a portrait scan (EGGER scans are portrait: fibre runs along picture height).
3. Keep the base `colour` white when the picture is the albedo. A tinted colour multiplies the scan
   and darkens it; use `colour` for solid materials and for a deliberate stain.
4. Set `projection` to `planar` for a board face and `box` for a cube/object whose faces all need it.
5. Use the decor direction only to fix an already-wrong picture; prefer the record's fibre axis and the node's
   decor direction (`node.decor_direction.set`) so one picture serves upright and horizontal parts.

## 3. Add realism with the right channel

- **Roughness noise** (`pattern`, `strength`, `scale` (MCP edit fields)): `brushed` on metal, `grain` on wood,
  `pores` on open-pore paint, `cloud` on worn plastic, `fine` as a light break-up. Strength 0.1–0.3
  is a variation; 0.8 is a different material.
- **Normal map** (`normal.picture`, `normal.strength`): use a tangent-space map derived from the
  same scan; strength 0.3–0.8 on wood and laminate, 0.1–0.4 on paint. Past 1 it reads as noise at
  grazing angles and costs samples.
- **Bump** (`bump` 0–1) reads the decor's luminance; it is not a second normal map and fights one.
  Prefer one of bump or normal per record.
- **Coat** (`weight`, `gloss`, `ior`, `tint`): satin lacquer gloss 35–55, semi-gloss 60–75, high
  gloss 85–95, water-clear `ior` 1.5–1.6. Keep the base's own roughness for the wood/laminate
  underneath and let the coat add the sharp reflection.
- **Specular** (`specular` 0–1): for opaque dielectrics it is the Fresnel strength; 0 is the old
  matte board, 0.5 is a normal dielectric, 1 is a wet or polished dielectric. Do not raise it to
  fake a coat.
- **Sheen** (`sheen`, `sheen_roughness`, `sheen_tint`): small values on cloth or a soft-touch
  laminate; tint near the base highlight, never a saturated complementary colour.
- **Emission** (`emission`, `emission_strength`): off unless the surface is a lamp. A default
  `emission_strength` with a black `emission` colour is harmless but means "off"; `emission_strength`
  is a radiance multiplier, not a brightness control for a board.

## 4. Source pictures honestly

- Prefer the workshop's own scan or the vendor's published decor sample; record the source and its
  licence in the task note. A vendor scan is used only where its licence permits; never copy a
  picture from another CAD program or a paid library.
- Generate a tileable procedural decor through the shared library layer when no scan exists:
  `z3l materials texture generate --family wood|parquet|laminate|marble|ceramic|fruit` (also
  Render → Materials window → Textures tab → Generate texture…, the Procedural tab's emboss relief
  maps, and MCP `texture_generate`). `crates/materials/src/generator.rs` draws a periodic sRGB PNG.
  - Families: `wood` (bands, fibres, knots), `parquet`/`laminate` (unique boards and grain),
    `marble` (veined), `ceramic` (tiles with continuous grout), `fruit` (organic skin with pores).
  - Ranges: `--width`/`--height` 32..=2048 texels (default 512), `--tile-width-mm`/`--tile-height-mm`
    10..=6000 mm (default 600, the real sheet the picture spans), `--repeat` 1..=8, `--seed`,
    `--palette "r,g,b;r,g,b"` 2..=4 linear RGB stops; family controls `--knot-frequency` 0..=64,
    `--knot-scatter` 0..=1, `--knot-size-mm` 2..=500, `--plank-angle` 0..<360 degrees,
    `--plank-width-mm` 10..=1000, `--plank-length-mm` 50..=6000, `--grout-mm` 0.5..=20. MCP JSON
    lengths are micrometres and angles millidegrees; the same seed and numbers give the same sheet.
  - `--as <folder/name.png>` names the destination under `textures/`; `--material <id>` attaches the
    picture as that Surface record's decor in the same operation and `--direction <deg>` sets its
    grain direction. `--replace` keeps a `.bak`; always `--dry-run` first, verify with `materials
    read` and a render. A Light refuses a decor; a bad value or a palette outside 2..=4 stops is refused by
    field name before any write. Match fibre axis like a scan: a horizontal-grain picture has `fibre = width`.
- PNG only, eight-bit RGBA, longest side at most 4096 texels (`materials::MAX_PICTURE_SIDE`). Keep
  the scan at a resolution that gives about 0.3–1 mm per texel at the real tile size.
- The material window's Picture button copies the chosen file into `textures/` under the library
  folder; a record names it relatively (`textures/name.png`).

## 5. Save, reset and verify

The material window is explicit: edit the draft, **Save** writes it, **Reset** discards a workspace
draft or restores a standard record by removing its workspace override. Standard records are edited
as overrides under the same id and marked with `*`; Reset removes the override. Every door — the
window, the CLI and the MCP `materials` tool — writes through the same operation layer
(`crates/materials/src/ops.rs`): it validates the whole library before touching a file, keeps the
replaced file byte for byte as `library.json.bak` (then `.2.bak`, …), logs the write and returns the
same JSON body. Never edit `library.json`, `libraries.json` or `textures/` directly.
1. Look at the 3D preview: orbit by dragging, zoom with the wheel, Reset view for the starting
   three-quarter view. Check the sphere (grazing reflection), cube (box projection) and plane (tile
   scale and grain).
2. Check the list chip: a decor record shows the picture tinted by its base colour. A white chip for
   a scan means the base colour is white and the chip fell back to colour — the list needs the decor
   thumbnail loaded.
3. Trace the swatch with `z3l materials preview <id> --out look.png --size 360x250 --samples 12`
   or MCP `preview`; this is not the actual scene. If tuning a scene, render its saved copy with the
   assigned material as well. Judge grain, sheen and coat at the size the person sees.
4. After a save, re-read the channels to prove what landed:
   `z3l materials read <id>`, `z3l materials list --name <text>`, or the MCP `materials` actions
   `read` and `list`; `z3l query <scene.z3l> render_materials` reads the same channels from a scene.
   The headless editor is `z3l materials edit <id> <channels>` (alias `set`), with `--dry-run` to
   validate and write nothing. `create`, `rename`, `duplicate`, `delete`, `override` and `reset`
   cover the record's lifecycle; `texture`, `folder`, `library` and `package` cover the assets and
   libraries; see `.pi/skills/material-library/SKILL.md`. The owner's skills and the CLI stay in
   step because both call the one layer.
5. A refusal is a sentence naming the field, the record, the library or the read-only external file;
   nothing was written and no backup was made. Treat a `dry_run` answer as the plan to repeat
   without it once the channels are right.

## 6. The assistant's surface

- MCP `materials` takes one JSON object with `action`: `list`, `libraries`, `textures`, `read`,
  `create`, `edit`, `rename`, `duplicate`, `delete`, `override_standard`, `reset_standard`,
  `folder_create`, `folder_rename`, `texture_import`, `texture_replace`, `texture_rename`,
  `texture_duplicate`, `texture_delete`, `library_connect`, `library_disconnect`,
  `library_rename`, `package_save`, `archive_export`, `archive_import`, `package_import`,
  `texture_generate`, `upgrade` and `preview`. Name `command_list` for `node.material.set` when a
  node must wear the record; `ui_open` with `{"surface":"materials"}` opens the window when attached
  (view state, no undo) and never edits the scene.
- An asset's `kind` (`surface` or `light`) is chosen at creation and never switched. A Light has
  `light` controls (colour or temperature, intensity, mask, spread, near fade, two-sided) and no
  base, coat or emboss; a Surface carries the base, coat, decor, normal map, roughness noise and
  emboss. Refusals name the record when the wrong kind's channel is asked for.
- Every mutation accepts `dry_run`; an invalid name, id, range, missing picture, duplicate name,
  read-only external library or in-use texture is refused before any file changes. A generated
  texture attaches to an existing Surface (`material` plus optional `direction`, or the CLI
  `--material <id> --direction <deg>`) in the same validated operation; a missing material or a
  Light target is refused naming it.

## 7. Banding records and their render appearance

Edge banding is a catalogue record of kind `edge-banding`, with `thickness` and `width` properties
(CLI `--thickness <mm> --width <mm>`) and a render appearance that is **two references into the
render library**, base plus optional finish — never a colour or picture written into the catalogue
(`docs/domain/nomenclature.md` §7). Author or edit it through the same validated writer as the
window card (`crates/catalog/src/author.rs`), never by editing package JSON:
```sh
z3l catalogue list --kind edge-banding
z3l catalogue read <item-id>
z3l catalogue create --kind edge-banding --package <package> --name "Oak ABS edge" \
  --thickness 2 --width 22 --decor oak --render-material <render-id> --render-finish <finish-id>
z3l catalogue edit <item-id> --render-material <render-id> --render-finish <finish-id>
z3l catalogue edit <item-id> --clear-finish          # base only
z3l catalogue edit <item-id> --clear-appearance      # unset both references
```

- `--render-material` is the base record's integer id in the **render library** (`z3l materials
  list`), `--render-finish` an optional coat record's id over it; a base or finish the library does
  not carry is refused by name and role, and a finish without a base is refused. An edit keeps every
  field it does not name (kind is never changed under the same id). `--decor` sets the record's
  `color` text property, not its render appearance; `--root <folder>` selects another catalogue.
- On a panel, banding stores the **catalogue `ItemId`** (a string such as `1-101`, not the render id)
  and takes thickness/width from that record. Apply one with `panel.edge_banding.set`; apply a panel
  set in one undo entry with `panel.edge_banding.set_many` (see `.pi/skills/headless-recipe-workflow/SKILL.md`).
  A missing render id stays the recorded gap; a missing catalogue record is a named diagnostic.
- Verify: `z3l catalogue read <item-id>` shows the appearance ids; `z3l query <scene.z3l> diagnostics`
  reports a missing band record; render a small picture and check the band against the board.

## 8. Reference values and further reading

- `references/values.md` — measured ranges by family: F0 metal colours, dielectric IOR, roughness,
  absorption, sheen and tile sizes.
- `references/recipes.md` — starting records for common cabinet materials and what to change when
  the preview looks off.
- Public references worth consulting for measured data: the Blender manual's Principled BSDF page,
  Google Filament's material guide, and the physically based value charts maintained at
  physicallybased.info. Use them for numbers and physical reasoning, never as a source of assets or
  wording.
