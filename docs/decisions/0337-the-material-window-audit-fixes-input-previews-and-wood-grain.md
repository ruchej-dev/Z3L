# 0337. The material window audit fixes numeric input, preview tiles and wood grain

- Status: Accepted; implements the owner's 2026-12-19 material-window audit as U206
- Date: 2026-12-19

## Context

The owner's third material-window audit found practical defects: fractional fields lost a
decimal point when the debounce rewrote `1.` as `1` (and the Russian layout decimal keys were
dropped), a picture already inside the workspace `textures/` folder was recorded as a missing
`-2.png` copy, the 3D preview had no pan, and several channel previews were misleading: the empty
normal slot drew yellow circles and a generic icon, the coat tile was a grey/base split with a
circle, roughness noise painted blocky cells, and the wood emboss presets broke into short waves
instead of long flowing grain. The built-in Support model read as three plates while its label
did not name a bracket.

## Decision

- **A number field keeps the text being typed.** `Scrub` commits a debounced value while focused
  but normalises the displayed text only on Enter or blur; `1.` stays `1.` until the next digit.
  `numeric_text` maps the Russian layout `ю`/`Б`/`б` decimal keys to `.` alongside the comma.
- **A picture already in `textures/` is named in place.** `texture_import` with no target returns
  the existing relative path instead of inventing a free `-2.png` name that is never written; an
  explicit target still copies or refuses a collision.
- **The preview pans by right or middle drag.** `PreviewView` carries a camera-plane `pan`
  clamped in view distances, `preview_camera` shifts eye and target together preserving the
  direction, and Reset view clears it; all remains view state.
- **Channel previews tell the truth.** The empty normal map states "No normal map" without a
  sketch, a map slot draws no generic placeholder icon, the coat tile is a labelled base/coat
  cutaway with thickness by weight and highlight sharpness by gloss, and the roughness variation
  tile is a continuous sampled field using the shader's pattern family instead of a cell grid.
- **Wood emboss flows along the grain.** `wood_figure` stretches its warp and breaks along the
  grain, places knots as grain-aligned cathedral bends, and reduces fine-line counts below the
  256-texel tile's aliasing limit; the wood presets keep their structure classes and tuning.
- **The Support preview model is labelled Bracket** (`Кронштейн`) so the built-in model's name
  matches the L-shaped part it shows.

## Consequences

- Fractional fields across the inspector, panels and the material window accept a dot typed at
  any pace and on a Russian keyboard; there is no behavioural change for whole numbers.
- Picking a library texture from the picker no longer writes a broken record or library refusal.
- The preview gesture set matches the Render place (orbit by drag, pan by right/middle drag,
  zoom by wheel), and Reset view restores the framing.
- Existing emboss preset descriptors keep their wire shape; the generated maps change, so a
  material revision regenerates its cached relief without a schema bump.
