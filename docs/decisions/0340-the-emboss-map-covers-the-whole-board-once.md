# 0340. The emboss map covers the whole board once

- Status: Accepted; implements the owner's 2026-12-19 board-sized emboss request as U209
- Date: 2026-12-19

## Context

The owner asked for the emboss not to be a 250 × 250 px pattern repeated across a panel, but a
map sized to the board, for example 2800 × 1200 mm, so the wood figure does not repeat every
240 mm. The old `Emboss` descriptor carried one square `scale` tile and generated a 256 × 256
periodic FFT map, cached per material revision and repeated by the shader across every face.

## Decision

- **Two board fields replace one square tile.** `Emboss` now carries `length` (along the grain)
  and `width` (across it), each 10 mm .. 6 m, default 2800 × 1200 mm. Library schema moves to 12;
  schema-11 files read their old `scale_um` only during the explicit upgrade and become a square
  board of that size, and schema-12 files write only `length_um` and `width_um`.
- **One non-periodic board map.** The generator was rewritten around analytic value/fractal noise
  evaluated in board millimetres over the full rectangle. Resolution is about 1 texel/mm with the
  long side capped at 2048 and the total at 2,097,152 texels (the default board gives 2048 × 878).
  The wood figure, warp, breaks and cathedral bends are normalised across the board width; pores,
  cracks and knot dents are physical millimetres, with pore/crack counts scaled by board area and
  capped at `MAX_BODIES`; the normal slope uses physical millimetres.
- **Surface mapping uses the board rectangle once.** `scene::EmbossMap` stores length and width,
  maps the face's planar coordinate divided by each side once (centred on the surface origin so a
  centred object never crosses the wrap seam), and the material window edits `Board length` and
  `Board width` in place of the old `Tile size` row. The flat preview's `EmbossMap` covers the whole
  board; the procedural map preview uses the rectangular image aspect.
- **CLI, MCP, UI and skill speak board length/width.** `EmbossEdit`, the material CLI flags
  (`--emboss-length-mm`, `--emboss-width-mm`), the Emboss card, messages, procedural inspector and
  the material-library skill are updated together.

## Consequences

- A 2800 × 1200 mm board shows one unique wood figure with no 240 mm repetition; panels smaller
  than the board show their own crop of it. Beyond the board rectangle the shader wraps at the
  board edge, as a board sheet would repeat past its own size.
- The generated map is about 7 MB of RGBA at default size; generation is a pure function cached per
  material revision, and tests use smaller boards for the preset matrix.
- Existing schema-11 workshop libraries require the explicit upgrade offer and write schema 12;
  standard and recipe library files are bumped to 12. The old `scale` flag and field are gone before
  1.0 (ADR 0096).
