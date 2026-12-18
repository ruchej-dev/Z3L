# 0338. The material window previews use a large picture and a close board

- Status: Accepted; implements the owner's 2026-12-19 preview follow-up as U207
- Date: 2026-12-19

## Context

The owner reported that every picture preview in the material window looked like a 64 px image
stretched to a large rectangle and that ticking Emboss did not visibly change the result. The
channel tiles and map slots were fed the same 24 px chip used for the library list chips, so a
board scan arrived blurred. The 3D preview drew the flat board on a 900 x 700 mm plane with the
camera 1.5 m away and a near-frontal key, so a 240 mm relief tile covered only about 50 pixels and
its sub-millimetre normal pattern was averaged away in the preview — Emboss changed under one
value in 255 per channel, invisible to the eye.

## Decision

- **A separate picture preview beside the chip.** The shell decodes each record's decor, normal
  map and emission mask once, keeps a 24 px chip for the library list and a 512 px fit-to-aspect
  copy for the window's channel preview tiles and map slots (`PICTURE_PREVIEW_SIDE`,
  `MaterialWindow::preview_picture` / `preview_picture_texture`). The chip and the large preview
  clear together on a catalog revision or picture replacement.
- **The flat preview board is a sample of a door's width, framed closely.** The flat shape is a
  520 x 390 mm vertical board centred at 195 mm, and the preview camera moves from its far
  three-quarter setup to (320, -560, 405) around the same (0, 0, 190) target (about 680 mm).
  All four shapes and the fitted 380 mm models still fit the frame, and a 240 mm material tile
  now covers over a hundred pixels of the preview instead of fifty.
- **The dark studio key is raking.** Its direction becomes (0.78, -0.20, 0.60) normalized, its
  colour 1.7 and its ambient level 0.06, so a board facing the camera reads pores, grain and
  emboss relief while the dark studio keeps its low-key character.

## Consequences

- The material window uploads one additional 512 px texture per picture path it shows, while the
  library list keeps its tiny chip; no document or library format changes.
- Every preview shape, built-in model and user model still fits the default camera; the camera
  orbit, pan, zoom and Reset view remain view state.
- An embossed flat board now differs visibly from a plain one in a traced preview at the default
  ST10 depth (peak at least 8/255 and mean above 0.2/255), and grain in a decor reads sharply.
