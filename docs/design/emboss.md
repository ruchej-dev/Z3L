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
   so no small tile repeats inside the board.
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
(scale, depth, grain angle, seed, band/fine counts, warp, break amount, pores, cracks, knots and
roughness contrast) stay editable so a workshop can author its own structure. Initial values are
calibrated against the owner's five reference images (ST10, ST28, ST29, ST38, ST36) and public
descriptions; the owner reviews the previews and finishes tuning the presets together.

| Code | Class | Main components | Depth, mm | Roughness |
|---|---|---|---|---|
| PG | PerfectSense Gloss | nearly flat, micro | 0.005–0.01 | 0.025 |
| HG | High Gloss | nearly flat, micro | 0.01–0.02 | 0.06 |
| PM | PerfectSense Matt | very fine grain | 0.02–0.04 | 0.42 |
| SM | Matte Silk | smooth fine grain | 0.02–0.04 | 0.48 |
| ST2 | Soft Pearl | fine pebble | 0.04–0.08 | 0.38 |
| ST15 | Office | low relief | 0.02–0.04 | 0.52 |
| ST9 | Soft Matte | soft micro grain | 0.03–0.06 | 0.58 |
| ST10 | Rough Deep Pores | coarse wood figure + deep interrupted pores | 0.25–0.55 | 0.56 |
| ST12 | Matte Pores | fibre + shallow dense pores | 0.12–0.28 | 0.58 |
| ST22 | Linear Deep Pores | deep linear grooves + long pores | 0.35–0.70 | 0.40 |
| ST28 | Feelwood Natural | dense flowing grain, knot swirl | 0.15–0.35 | 0.50 |
| ST29 | Feelwood Ambience | broad flowing grain, shallow depressions | 0.15–0.35 | 0.50 |
| ST38 | Feelwood Conifer | wide bands, long brushed fibres | 0.35–0.70 | 0.34 |
| ST37 | Feelwood Rift | cracks, knots, grain | 0.35–0.75 | 0.52 |
| ST33 | Feelwood Craft | brushed grooves + open pores | 0.25–0.55 | 0.42 |
| ST36 | Feelwood Rough | dense rough grain | 0.30–0.60 | 0.62 |

## Z3L integration (task Y19)

- Material record gets an `Emboss` descriptor: `kind` (preset or custom), `scale_mm`, `depth_mm`,
  `grain_angle`, `seed`, optional ridge/valley roughness contrast.
- Generate tileable height and derived normal + roughness in Rust on a worker when the material
  revision changes; cache by revision. No authoring normal map is needed.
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
noise is evaluated directly in board millimetres. The wood figure is normalised across the board
width, so the preset bands, fine lines, warp and cathedral arches take the board's full scale;
pores, cracks and knots are physical millimetres on the board, with pore and crack counts scaled by
board area and capped at `MAX_BODIES`.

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

The generator is cached per material revision in the frame's `scene::Decors` set: one library
generation generates one map per record and a newer revision clears it. Built-in presets are the
table above transcribed into `EmbossSettings` values (with the prototype's seeds, depths and
roughness pairs); the owner reviews the previews and finishes calibration of those numbers against
physical samples. The material window (U205, ADR 0333) shows a readable preset title beside its
code, a four-tile visual Variation picker in place of the raw seed, a live shaded relief preview,
a collapsed Generator settings fold for custom rows, and Save as map writes the recipe into the
workspace library's named procedural maps; the Procedural maps tab lists built-ins and saved maps
with generated previews and loads one into the draft.
