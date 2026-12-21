# Contact-sheet iteration

A photo-staged render is chosen by comparison, not by one attempt. Render several small variants
that differ in one variable, tile them into a contact sheet, and pick with the eyes before
spending samples on the final frame.

## The loop until a batch/crop command exists

The render command takes one scene, one output and the flags in `references/exposure-studio.md`.
The batch/crop render task (`U192`) is not built yet, so a short shell loop writes one small PNG
per variant and the sheet is assembled offline with ImageMagick (`montage`) or a scratch script:

```sh
mkdir -p work/looks
target/debug/z3l render work/kitchen-02.z3l --out work/looks/v1.png \
  --size 480x360 --samples 8 --camera scene --studio 6 --exposure 0.85
target/debug/z3l render work/kitchen-02.z3l --out work/looks/v2.png \
  --size 480x360 --samples 8 --camera scene --studio 9 --exposure 0.94
target/debug/z3l render work/kitchen-02.z3l --out work/looks/v3.png \
  --size 480x360 --samples 8 --camera scene --studio 12 --exposure 1.05
montage work/looks/v1.png work/looks/v2.png work/looks/v3.png \
  -tile 3x1 -geometry +4+4 work/looks/sheet-exposure.png
```

Each variant's name should say what changed (`v1-studio6-exp085.png`), or keep a sibling text file
with the exact command lines. A sheet of unlabelled tiles cannot be reproduced.

## One variable per sweep

Change one of these per sweep and keep the rest fixed:

- camera eye height / target / `fov_y`;
- key sun intensity and direction;
- window or fill power and face size;
- studio percentage;
- exposure stops;
- material roughness or grain direction.

Record in the log: the scene file each variant rendered, the exact flags, the tile name and the
verdict (`keep`, `too dark`, `highlights blown`). The winner's exact numbers become the final render
command.

## What to look for on the sheet

- **Composition**: is the furniture fully in frame, is the eye height believable, do verticals
  stand calm?
- **Light ratio**: does the key read against the fill, or has the picture gone flat?
- **Exposure**: are the brightest boards still showing grain, are the shadows open enough?
- **Background/studio**: is the studio lifting the room or washing it out?
- **Materials**: distinct woods, no grey placeholder, grain along the right axis.

## Before trusting a tile

- Check the render's exit code **and** its stderr; a failed node prints its sentence to stderr and
  exits nonzero (U190). A zero exit with a blank or missing panel is a geometry failure — run
  `target/debug/z3l validate <scene.z3l>` and fix the scene before comparing looks.
- Do not use `--only` as the sole verification: it frames one node and can hide a failure elsewhere;
  use it only to inspect a detail, and render the whole scene for the sheet.
- Judge noise only at high samples (256+), with `--no-denoise` when a board's texture looks smeared;
  a 4–8 sample draft is for composition and balance, not for a grain verdict.
- Tile crops at the same scale; comparing a 480 px tile against a 1600 px crop hides detail loss.

## When the batch/crop command lands

U192 adds a crop/region render and a batch/sweep mode. Until it exists the shell loop above is the
procedure; when it exists, replace the loop with the documented batch flags and keep the same
discipline — one variable per variant, labelled outputs, stdout and stderr captured, whole-scene
verification, exact final settings recorded.
