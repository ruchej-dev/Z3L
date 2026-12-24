# Contact-sheet iteration

A photo-staged render is chosen by comparison, not by one attempt. Render several small variants
that differ in one variable, tile them into a contact sheet, and pick with the eyes before
spending samples on the final frame.

## Native batch render (U192 is implemented)

Use a fresh output directory and keep the scene, camera, studio and size fixed while varying exposure.

```sh
target/debug/z3l render-batch work/kitchen-02.z3l --out work/looks-exp \
  --size 480x360 --samples 8 --camera scene --studio 9 --sweep exposure=0.85,0.94,1.05
```

The CLI writes numbered variant images, contact-sheet.png and metadata.json. The supported sweep
keys are size, samples, studio, exposure, camera; repeated sweeps form a Cartesian product (at most
64 variants), so vary one key per comparison. Read the current `z3l --help` and `app/src/cli.rs` for
`--manifest` shape and base flags. Scene-changing light or material experiments need separate scene
copies/recipes, not invented sweep keys.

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

## Inspect one region

Use `--crop x,y,w,h` or `--region <node>` on a fixed camera/frame, never both. This is diagnostic
only; retain an uncropped whole-scene render. Use separate render calls if the installed binary
predates U192, and record exact flags and outputs.
