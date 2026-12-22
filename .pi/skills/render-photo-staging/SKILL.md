---
name: render-photo-staging
description: "Stage and iterate a photo-real still render of a Z3L scene: work on a copy, inspect geometry and materials, rig lights (sun, window, practicals), choose camera and lens, balance exposure and studio, judge noise at high samples, compare variants with small contact renders, and save the scene and PNG with the exact settings. Use when a scene needs a photographic picture rather than a defect check."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: render-photo-staging
---

# Stage the picture, then render it

## Execution contract — read before staging

1. Separate a visual defect from an artistic choice. If geometry, missing light transport, black patches or noise is wrong, route to `visual-render-check` before tuning the look.
2. Validate the scene and inspect its geometry/materials before staging. Work on a copy and preserve the original.
3. Change one variable per comparison (camera, light, exposure, material or denoiser). Keep a low-cost contact render until composition is approved.
4. Do not compensate for a broken material, blocked light or bad geometry by raising samples or exposure. Record the observed cause and evidence.
5. Save exact camera, lights, render settings, output path and final scene path. Inspect the final image; a zero exit code is not visual approval.

A photographic result comes from staging, light ratios, exposure and lens choice, not from raising
the sample count. Build the picture in layers on a copy, compare one variable at a time, and only
then spend samples on the final frame. This skill stages the look; use
`.pi/skills/visual-render-check/SKILL.md` to diagnose a defect in the image (black patches,
speckle, framing, viewport-versus-render disagreements).

## 1. Protect the owner's file and inspect

Copy the scene once and work on the copy; never edit the owner's original in place.

```sh
cp <owner.z3l> work/kitchen-01.z3l
target/debug/z3l query work/kitchen-01.z3l diagnostics
target/debug/z3l query work/kitchen-01.z3l render_materials --compact
target/debug/z3l query work/kitchen-01.z3l nodes --kind light --jsonl
target/debug/z3l query work/kitchen-01.z3l nodes --kind camera --jsonl
target/debug/z3l query work/kitchen-01.z3l tree
```

Read the box and the big groups before touching anything:

```sh
target/debug/z3l query work/kitchen-01.z3l box
target/debug/z3l query work/kitchen-01.z3l bounds --id <group>
target/debug/z3l scene info work/kitchen-01.z3l --compact
target/debug/z3l validate work/kitchen-01.z3l
```

`validate` must pass before you spend a render on the scene; a broken panel is a geometry defect
and belongs to `headless-recipe-workflow` or the panel feature skill, not to staging.

## 2. Stage in layers

Each layer is its own recipe file under a scratch folder; apply it with `z3l run … --out` so every
stage is reproducible and leaves the previous file intact. Keep the owner's file untouched.

1. **Room and background** — walls, floor, ceiling, window opening. Omit or hide the camera-side
   walls for a cutaway; offset a wall about 1 mm from a cabinet back so no faces are coplanar.
2. **Lights** — a key sun or window area, a fill, and warm practicals, chosen for the light ratio
   the picture wants. See `references/lighting-rigs.md`.
3. **Camera and lens** — place the camera on the open side of the room, aim it, choose the field of
   view, aperture and focus. See `references/camera-lens.md`.
4. **Materials and finish** — assign render materials and check fibre/grain direction before
   judging the light. See `references/material-finish.md`.
5. **Exposure and studio** — balance the render flags against the staged lights. See
   `references/exposure-studio.md`.

Recipes are one JSON object per line and one command per line:

```sh
target/debug/z3l run work/kitchen-01.z3l --commands work/stage-light.jsonl \
  --out work/kitchen-02.z3l --dry-run
target/debug/z3l run work/kitchen-01.z3l --commands work/stage-light.jsonl \
  --out work/kitchen-02.z3l
```

`--dry-run` dispatches every command and writes nothing, but it checks the resulting geometry too
(`run` validates by default; `--no-check` opts out). Read stdout **and** stderr; a failure names the
line and leaves the output file unwritten.

## 3. Units that bite

Every command's schema carries a `unit` annotation; read `z3l commands --json` for the exact shape
and never assume a number is a length. The traps measured in the kitchen session:

| Parameter | Unit |
|---|---|
| `node.placement.set` `placement.translation` | millimetres, float (e.g. `[2100, 4600, 1600]`) |
| `node.placement.set` `placement.rotation` | unit quaternion `[x, y, z, w]`, identity `[0,0,0,1]` |
| `camera.aim.set` / `light.aim.set` `target` | micrometres, integer world point |
| `camera.create` / `light.create` `look_at` | micrometres, integer world point |
| `camera.projection.set` `fov_y` | millidegrees (`44000` = 44°) |
| `camera.lens.set` `aperture`, `focus`, `sensor_height` | micrometres (`8000` = 8 mm radius, `3700000` = 3.7 m, `24000` = 24 mm film) |
| `light.params.set` `size` | micrometres (`1700000` × `40000` = 1.7 m × 40 mm strip) |
| `light.params.set` `intensity` | sun multiplier (dimensionless) or point/area watts |
| `panel.edge_profile.set` `top_radius`/`bottom_radius`, `offset`, `length` | micrometres (`6000` = 6 mm) |

A camera translated with micrometres lands kilometres away and renders black; a target in
millimetres aims at the floor near the origin. Aim and placement are different fields with
different units — check both.

## 4. Iterate small, judge at high samples

Render quickly to compare staging variants:

```sh
target/debug/z3l render work/kitchen-02.z3l --out work/v1.png \
  --size 800x550 --samples 8 --camera scene --studio 9 --exposure 0.94
```

Change one variable per variant (camera eye, sun or fill power, studio, exposure) and keep the
settings in the file name or a sibling note. Use the native contact sheet from render-batch; see
`references/contact-sheets.md`. Once the composition and balance are right, re-render the chosen
look at high samples (256–1024) to judge denoise, true grain and specular noise; use
`--no-denoise` to inspect the raw samples when a board's texture looks smeared.

The current CLI supports `render-batch` with `--sweep` or `--manifest`, and `render` supports
`--crop x,y,w,h` or `--region <node>` (not both). See `references/contact-sheets.md`. Use a full
frame for the final verdict.
`--only` frames one node's own bounds and is a diagnostic view, not a verification of the whole
scene.

## 5. Finish and record

1. `z3l validate <final-scene.z3l>` passes with zero failures.
2. The active camera is set (`scene.active_camera.set`) and the final render uses `--camera scene`.
3. Render the final PNG at the chosen size and high samples, and keep the exact command line.
4. Save the staged scene and the PNG under their final names, and record the recipe chain, the
   final numbers and the output paths in the session note.
5. Look at the final PNG with `visual-render-check` before reporting it; exit code zero is not a
   visual review.

## Kitchen reference walkthrough

A measured photo-staged kitchen (the `kitchen-studio` copy, keeping the owner's scene untouched):

- Camera created/aimed: eye `[2150, 4650, 1520]` mm or `[2100, 4600, 1600]` mm, target
  `[1300000, 950000, 1060000]` µm or `[1300000, 950000, 1080000]` µm, `fov_y` `45000` or `44000`,
  lens `aperture` `8000` µm, `focus` `3700000` µm; `scene.active_camera.set` to that camera.
- Key sun intensity `2.8`, colour `[1, 0.94, 0.84]`; window area `1000 × 1300` mm at `3800` W,
  colour `[0.95, 0.97, 1.0]`; fill area `1600 × 1300` mm at `1000` W; ceiling point `160` W and
  pendant point `80` W; warm strip area `1700 × 40` mm at `110` W (later variant: `220` W with
  pendant `150` W, ceiling `170` W).
- Final render: `--size 1600x1200 --samples 1024 --studio 9 --exposure 0.94 --camera scene`.
- Outputs: staged scene `kitchen-photo.z3l` and picture `kitchen-photo.png`; the earlier
  `kitchen-studio.z3l` / `kitchen-studio.png` kept beside them; recipes and previews under the
  session's `studio-work/photo/` scratch folder.

The numbers are a starting point measured on that scene, not universal defaults: the light powers,
studio percentage and exposure belong to one room, camera and material set. Copy the pipeline,
re-measure the balance on your own scene.
