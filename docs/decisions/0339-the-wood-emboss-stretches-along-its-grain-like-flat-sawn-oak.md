# 0339. The wood emboss stretches along its grain like flat-sawn oak

- Status: Accepted; implements the owner's 2026-12-19 wood-emboss follow-up as U208
- Date: 2026-12-19

## Context

The owner compared the generated wood emboss presets with a real oak board reference and found
that the waves were still too short and isotropic, with no control for stretching them along the
length of the grain. The generator already stored `fibre_stretch` in a custom emboss row, but the
wood figure ignored it, used a fixed warp stretch of 7 and broad round knot bends, and the preset
rows kept the default value of 4.

## Decision

- **`fibre_stretch` is the grain stretch of the whole pattern.** The existing generator setting
  (already in library schema 11, so no wire change) drives the wood figure as well as the brushed
  fibre field. In `wood_figure`, the warp's spectral stretch, the secondary warp, the break mask
  and the cathedral bend's along-grain radius all use it; larger values draw the figure out along
  the grain.
- **The Emboss card shows Grain stretch for every emboss.** The row is a shared `Scrub` field
  (1..=64, decimal 0.1) beside Depth, Tile size and Grain angle, labelled `Grain stretch` /
  `Вытягивание по длине`. Editing it on a built-in preset converts the row to a custom emboss
  carrying the preset's settings with the new stretch, keeping the current depth, roughness,
  contrast and seed; the same field is removed from the custom generator fold so it appears once.
- **The wood presets are retuned for long flat-sawn figure.** ST10, ST28, ST29, ST38 and ST36
  carry stretch 16, 20, 18, 22 and 18, finer long fibres (76–80 lines), steadier warp and
  narrower, longer cathedral bends; ST38 keeps a small brushed fibre layer with the same stretch.
- **The result is shown on a tall oak board.** The implementation note records generated
  comparison pictures: a tall board pattern reference beside the owner's oak scan, the product's
  wood-coloured preview with ST10 and ST28, and ST28 at stretch 4, 20 and 32.

## Consequences

- Existing library files keep loading unchanged; a preset record's generated relief changes
  because its rows are code, and a custom row's stored `fibre_stretch` immediately affects both
  its wood figure and brushed fibre.
- The Emboss card grows by one row; the Emboss field column still scrolls inside the minimum
  window and the existing layout tests cover the new row.
- Grain stretch is a generator setting, not a descriptor field: a preset converted by editing it
  becomes a custom row in the draft and saves like any custom emboss.
