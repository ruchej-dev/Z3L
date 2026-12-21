# 0388. A firefly is an uncertain spike above four times its local median

- Status: Accepted; refines [0376](0376-the-filter-runs-split-with-a-guide-of-geometry-material-and-visibility.md)
- Date: 2026-12-21

## Context

The etalon scene's 1584 × 915, 32-sample render (`local/scenes/etalon/etalon-scene.z3l`) shows
many large white firefly stars on the ceiling, walls and floor. The raw samples are identical
between Y40 and HEAD (raw AOV byte-identical), so the path transport — Y37 glazing, Y38 ray bias,
Y39 retirement, Y42 portal mesh — is not what changed. The stars appear with Y41's split filter:
a single rare indirect sample leaves a pixel far above its neighbours (ten times the local median
in the frame), below the old 32-times median guard, and the demodulated indirect filter's
`DEMODULATED_SIGNAL_SIGMA = 3.0` brightness stop keeps a neighbouring tap weight near 0.9 for
that difference, so the filter spreads the spike into a several-pixel white halo (a 400 × 231
128-sample crop row reads 113 at the wall, 189–199 across five pixels around the spike with Y41,
against 106–142 and one 238 centre with Y40; the star's raw indirect AOV is 249 beside 16–23).

## Decision

- **The median guard also takes an uncertain local spike.** A pixel whose relative error
  (`relative_error(mean, variance)`) is above `FIREFLY_UNCERTAINTY = 0.5` and whose luminance is
  above `FIREFLY_UNCERTAIN_RATIO = 4.0` times its three-by-three local median (with the existing
  `FIREFLY_FLOOR = 0.02`) is scaled to that median before the à-trous levels, beside the existing
  `FIREFLY_RATIO = 32.0` guard. A single rare sample has an error bar of the order of its mean
  (relative error ~0.7–1.0); a resolved highlight of the same brightness has many agreeing samples
  (relative error ~0.01–0.1) and is left untouched. The demodulated indirect frame keeps its wide
  `DEMODULATED_SIGNAL_SIGMA`, `SIGMA_RADIANCE = 0.1`, the blend target and the split filter.
- **The guard runs per filtered frame before the levels**, so it suppresses the spike in both the
  direct and indirect frames without changing the guide or the split classification.

## Consequences

- Etalon 1584 × 915 at 32 samples: 404 bright isolated speck pixels by the five-by-five-median
  metric before, 208 after (the Y40 single filter read 266; the threshold in the etalon test is
  320); the ceiling and wall crops show the clean surface with the big white stars gone. The
  synthetic unit test's uncertain indirect spike reads 0.227 in the filtered picture before and
  0.115 after, while its converged highlight keeps 2.84.
- The Y36 reference bench at 64 samples stays within its limits and the caustic improves slightly:
  interior 0.295177, glossy 0.070889, caustic 0.007123 (Y41 recorded 0.007542), wood 0.001441.
- `app/src/cli/render.rs` gains the ignored etalon probe
  `the_etalon_render_has_no_firefly_stars`; `crates/final/src/denoise.rs` gains
  `an_uncertain_indirect_firefly_is_not_spread_into_a_star_while_a_highlight_stays`.
