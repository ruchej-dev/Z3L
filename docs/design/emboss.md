# Procedural emboss for furniture surfaces

Status: design draft with a Python prototype in `target/design/emboss/` (not product code; the port
to Rust is task Y19). The reference boards' public descriptions in the EGGER structure list were
used only to understand the classes of relief; no EGGER scans, pixels, normal maps or interface
text are copied.

## Why

Furniture boards show a tactile relief even when the decor has no normal map: high-gloss lacquer
is almost flat, matte films have fine isotropic grain, wood reproductions have pores along the
fibre, and the Feelwood structures have a flowing wood figure around knots and cracks. A render
needs the same relief, but it must come from our own data.

## Algorithm

1. **Periodic height field `h(x,y)` in millimetres** over a tile (preview 240 mm; production
   300–600 mm). All noise is periodic (FFT spectral synthesis), so the tile is seamless.
2. **Spectral noise** `spectral(beta, stretch, angle)`: `beta` sets fractal scale, `stretch`
   elongates along the grain, `warp` bends coordinates with a low-frequency field.
3. **Components**:
   - `micro(sigma)` — fine isotropic grain (lacquer/matte film, ST2/ST9/ST15/PM/SM/HG/PG);
   - `wood_grain()` — stream function `psi = v + warp + sum(knot_amp * exp(-r2))`; iso-lines
     of `psi` give flowing fibres, large bands (`bands`) and fine lines (`fine`) are combined,
     a break mask interrupts lines along the grain;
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
