# Procedural emboss for furniture surfaces

Status: built (Y19, ADR 0329). The Python prototype in `target/design/emboss/` was the reference
for the port; the product generator is `crates/materials/src/emboss.rs` and the record carries the
`emboss` descriptor described below under "As built". The reference boards' public descriptions in
the EGGER structure list were used only to understand the classes of relief; no EGGER scans,
pixels, normal maps or interface text are copied.

## Why

Furniture boards show a tactile relief even when the decor has no normal map: high-gloss lacquer
is almost flat, matte films have fine isotropic grain, wood reproductions have pores along the
fibre, and the Feelwood structures have a flowing wood figure around knots and cracks. A render
needs the same relief, but it must come from our own data.

## Algorithm

1. **Non-periodic height field `h(x,y)` in millimetres** over the board rectangle (default
   2800 × 1200 mm): every noise field is analytic value noise evaluated in board millimetres,
   so no small tile repeats inside the board. Pattern cells are physical millimetres at the
   240 mm reference tile's scale (U210), so a grain line keeps its width on a 600 mm test board
   and on a 2800 mm sheet; a bigger board shows more grain, not coarser grain.
2. **Value/fractal noise**: `stretch` elongates features along the grain, `warp` bends the
   wood stream function with a low-frequency field.
3. **Components**:
   - `micro(sigma)` — fine isotropic grain (lacquer/matte film, ST2/ST9/ST15/PM/SM/HG/PG);
   - `wood_grain()` — stream function `psi = v + warp + sum(knot_amp * exp(-r2))`; `fibre_stretch`
     (`Grain stretch` in the card) is the grain stretch: the warp, breaks and each knot's cathedral
     bend all elongate along the grain as the value grows, so iso-lines run long with a slow bow;
     large bands (`bands`) and fine lines (`fine`) are combined, a break mask interrupts lines
     along the grain;
   - `add_aligned_pores()` — short pores aligned with the local grain tangent, not a fixed angle;
   - `add_cracks()` — thin deep cracks along the grain with tapered ends;
   - `add_knot()` — elliptical knot with ring relief and dent.
4. **Height → normal**: `nx = -dh/dx`, `ny = -dh/dy`, `nz = 1`, normalised; `px_per_mm` converts
   pixels to millimetres. Height (bump) is the source of truth; normal is derived, never drawn
   independently, so bump and normal stay consistent.
5. **Roughness**: `rough = base + delta * valley(h) + micro variation`. Pore/groove structures
   have glossier ridges and matte valleys; matte films have high uniform roughness with fine
   variation.
6. **Preview**: one directional raking light and a GGX-like highlight reveal relief and roughness
   without a colour texture.

## Preset classes (start values; built-in presets per ADR 0324)

The public EGGER structure classes are shipped as built-in presets. The raw generator settings
(board length/width, grain angle, seed, band/fine counts, warp, break amount, pores, cracks, knots
and roughness contrast) stay editable so a workshop can author its own structure. Initial values
were checked against the owner's first references (ST10, ST28, ST29, ST38, ST36) and public
descriptions; U210 recalibrated the wood presets and depths against the 1300 × 2800 mm EGGER
72 dpi scans (H3078_ST22 and the six workshop decors), so the grain spacing matches the decor at
its real physical size.

| Code | Class | Main components | Default depth, mm | Roughness |
|---|---|---|---|---|
| PG | PerfectSense Gloss | nearly flat, micro | 0.008 | 0.025 |
| HG | High Gloss | nearly flat, micro | 0.015 | 0.06 |
| PM | PerfectSense Matt | very fine grain | 0.030 | 0.42 |
| SM | Matte Silk | smooth fine grain | 0.030 | 0.48 |
| ST2 | Soft Pearl | fine pebble | 0.060 | 0.38 |
| ST15 | Office | low relief | 0.030 | 0.52 |
| ST9 | Soft Matte | soft micro grain | 0.045 | 0.58 |
| ST10 | Rough Deep Pores | wood figure + interrupted pores | 0.240 | 0.56 |
| ST12 | Matte Pores | fibre + shallow pores | 0.140 | 0.58 |
| ST22 | Linear Deep Pores | fine linear grooves + long pores | 0.240 | 0.40 |
| ST28 | Feelwood Natural | flowing grain, knot swirl | 0.200 | 0.50 |
| ST29 | Feelwood Ambience | broad flowing grain, shallow depressions | 0.200 | 0.50 |
| ST38 | Feelwood Conifer | wide bands, long brushed fibres | 0.240 | 0.34 |
| ST37 | Feelwood Rift | cracks, knots, grain | 0.320 | 0.52 |
| ST33 | Feelwood Craft | brushed grooves + open pores | 0.240 | 0.42 |
| ST36 | Feelwood Rough | dense rough grain | 0.280 | 0.62 |

## Z3L integration (task Y19)

- Material record gets an `Emboss` descriptor: `kind` (preset or custom), board `length`, `width`,
  `depth`, `grain_angle`, `seed`, optional ridge/valley roughness contrast.
- Generate one board-sized non-periodic height map and derived normal + roughness in Rust on a
  worker when the material revision changes; cache by revision. No authoring normal map is needed.
- Shader consumes the generated normal and roughness; every descriptor field enters the formula.
  Alternative direct shader evaluation is possible but more expensive for path tracing.
- The desktop prototype in `target/design/emboss/emboss_generator.py` produced the visual
  reference `target/design/emboss/contact-sheet.png`; parameters are calibrated against public
  descriptions and must be tuned against physical samples/macro photos for a specific board.

## As built (Y19)

The generator is a pure function of the descriptor in `crates/materials/src/emboss.rs`: no file,
no GPU and no clock. It builds one non-periodic map over the board rectangle: output resolution is
about 1 texel per millimetre with the long side capped at `MAX_MAP_SIDE = 2048` and the total count
at `MAX_MAP_TEXELS = 2_097_152` (default 2800 × 1200 mm gives 2048 × 878), and the analytic value
noise is evaluated directly in board millimetres.

Every pattern cell is a physical millimetre size on the 240 mm reference tile (U210): the wood
figure's `bands`/`fine` counts are cycles per 240 mm (so ST10's 18 bands are ~13 mm apart and 54
fine lines ~4.4 mm apart, independent of the board width), the fine micro cell is 1.8–12 mm, the
fibre lines are 2 mm across the grain stretched along it, and a knot's radius is its own
millimetres. Warp displacement follows the same 240 mm cycle scale. Pores, cracks and knot dents
are physical millimetres on the board, with pore and crack counts scaled by board area and capped
at `MAX_BODIES`. This is why a 2800 × 1300 mm ST22 map matches the grain spacing of the
H3078_ST22 scan (mean across-grain line spacing ~2.2 mm) instead of drawing 5× coarser figure.

The record's descriptor (`materials::Emboss`, and named workspace procedural maps in library schema 12, U209):

| Field | Meaning | Range |
|---|---|---|
| `kind` | a built-in preset code (`pg`, `hg`, `pm`, `sm`, `st2`, `st15`, `st9`, `st10`, `st12`, `st22`, `st28`, `st29`, `st38`, `st37`, `st33`, `st36`) or `custom` with a row of raw settings | — |
| `length` | the board length along the grain the map covers | 10 mm .. 6 m (default 2800 mm) |
| `width` | the board width across the grain the map covers | 10 mm .. 6 m (default 1200 mm) |
| `depth` | the physical relief depth; it sets the normal slope | 0 .. 2 mm |
| `grain_angle` | the rotation of the whole pattern in the surface plane | `0..<360°` |
| `seed` | the generator seed; one descriptor generates one map | any `u32` |
| `roughness` | the roughness the ridges have, written into the map's alpha | 0 .. 1 |
| `contrast` | how much rougher a valley is than its ridge (`roughness + contrast·valley`) | 0 .. 1 |

A custom row's editable settings (`EmbossSettings`) are the prototype's knobs: `micro` and
`micro_size`, `film`, `pebble`, wood figure `bands`/`fine`/`warp`/`band`/`fine_weight`/`breaks`/
`band_shape`/`valley`, fibre `fibre`/`fibre_stretch` (the grain stretch for both the wood figure and the brushed fibre field)/`fibre_warp`/`fibre_shape`, pores (`pores` count,
`pore_length`, `pore_width`, `pore_depth`, `pore_jitter`, `pore_shape`), cracks (`cracks`,
`crack_length`, `crack_width`, `crack_depth`), up to four `knots` (`u`, `v`, `radius`, `depth`,
`swirl`, `rings`) and `rough_micro` for the roughness noise. Lengths in the row are physical
millimetres on the 240 mm reference tile; the generator evaluates them in board millimetres and
the normal slope is physical (`depth × height gradient`).

The map is RGBA: RGB is the tangent-space normal encoded `0.5 + 0.5·n` (winding-consistent with the
surface's own tangent frame built from the emboss coordinate) and A is the finished roughness. The
tracer reads it as a picture in the decor table (`scene::EmbossMap` on the drawable, sampled at the
surface's own local coordinate divided by the board length and width once), tilts the shading
normal and replaces the scalar roughness with the alpha; the preview reads the same generated map.
A decor scan and its emboss record share the same board: the six EGGER workshop materials carry
1300 × 2800 mm decors with a height fibre, so their emboss is `length 2800, width 1300,
grain_angle 0` and its grain runs along the decor's. The workshop records keep the calibrated
preset and clear the old scan-derived normal map and bump, because the shader applies a normal map
after the emboss and the stale map would replace the procedural relief and alias into a grid.

The generator is cached per material revision in the frame's `scene::Decors` set: one library
generation generates one map per record and a newer revision clears it. Built-in presets are the
table above transcribed into `EmbossSettings` values (with the prototype's seeds, depths and
roughness pairs); U210 retuned the wood presets' band/fine spacing, warp, fibre and pore counts and
depths to the physical scans, and the owner reviews the previews and continues calibration against
physical samples. The material window (U205, ADR 0333) shows a readable preset title beside its
code, a four-tile visual Variation picker in place of the raw seed, a live shaded relief preview,
a collapsed Generator settings fold for custom rows, and Save as map writes the recipe into the
workspace library's named procedural maps; the Procedural maps tab lists built-ins and saved maps
with generated previews and loads one into the draft.
