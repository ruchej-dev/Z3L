# 0341. The emboss grain is physical at the decor scans' scale

- Status: Accepted; implements the owner's 2026-12-19 scale match request as U210
- Date: 2026-12-19

## Context

U209 made the emboss map cover the whole board once, but to fill a 2800 mm sheet it normalised the
wood figure to the board width (1200 mm) and floored micro/fibre cells to the output texel size.
The owner compared the previews with the EGGER 72 dpi decor scans — H3078_ST22, a 1300 × 2800 mm
scan whose grain lines are only a few millimetres apart — and reported the emboss was much too
large; the map also could not be written into the six existing EGGER records without clearing an
old normal map that the shader applies after the emboss.

## Decision

- **Pattern cells are physical millimetres on the 240 mm reference tile.** The wood figure's
  phase and warp divide board millimetres by `REFERENCE_TILE_MM` instead of the board width, so
  `bands`/`fine` keep their cycle spacing on every board size. Micro/pebble/fibre/film cells are
  physical millimetres, a knot uses its own millimetre radius stretched along the grain, and a new
  test compares the across-grain wavelength on a 600 mm and a 1800 mm ST22 board.
- **The wood presets are retuned to the scans and to visible relief.** Band/fine counts that were
  calibrated on the old 256 px tile are reduced to stay above the 1.37 mm map texel
  (54 fine lines on ST10/ST28/ST29/ST38/ST36), warp and fibre-pore settings are brought to the scan
  scale, and default depths drop to 0.14–0.32 mm on the textured wood presets so the calibrated
  normal slopes read as relief rather than rough grooves. ST2's pebble stayed a flat film.
- **The workshop's six EGGER records carry the calibrated emboss.** H1277/H1334/H1713 (ST9),
  H1424/H1474 (ST22) and H1189 (ST10) are edited through the materials CLI to their preset with
  board `length 2800`, `width 1300`, `grain_angle 0`, matching their 1300 × 2800 mm decor scans;
  their old normal map and bump are cleared, because the old map overwrote the procedural emboss
  and aliased into a grid. The old library file is kept as the upgrade/edit backup.

## Consequences

- A grain line keeps its width when a board is enlarged or shrunk; the preset matrix, anisotropy,
  knot-locality, grain-stretch and flat-film class tests are updated to the physical cells.
- The six EGGER materials show their emboss on preview and render; their orphaned
  `*-normal.png` files remain in `textures/` until a person deletes them from the Textures tab.
- The emboss presets' default depths change, so old custom records that pinned a depth keep it and
  preset records take the new defaults on upgrade to the current build.
