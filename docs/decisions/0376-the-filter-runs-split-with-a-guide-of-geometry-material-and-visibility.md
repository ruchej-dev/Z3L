# 0376 — The filter runs split with a guide of geometry, material and visibility

Date: 2026-12-21
Status: Accepted

## Context

Y21 put the split demodulated direct/indirect filter behind a time budget, so an ordinary render
still filtered one combined radiance buffer: the noisy indirect part decided how much a sharp direct
shadow was blurred. Its guide carried only albedo, shading normal and distance, so a shadow edge on
a uniform wall was not an edge; `SIGMA_RADIANCE = 0.4` kept four fifths of a 20 % step; and the
blend `r² / (r² + t²)` with `t = 0.2 %` was about one at working sample counts, so the filtered
picture all but replaced the samples. Y40's AOV matrix made all of this measurable (`plan/notes/Y40.md`).

## Decision

- **The split direct/indirect filter is the default for every render.** The direct frame takes the
  ordinary edge-avoiding filter; the diffuse indirect frame is demodulated by the primary albedo,
  filtered with `DEMODULATED_SIGNAL_SIGMA = 3.0` and multiplied back. Zero levels still returns the
  finite sample mean unchanged, and a time budget keeps the single-buffer picture only as the
  diagnostic comparison (`Accumulation::single`).
- **Classification follows the path vertex, not the first bounce.** A path turns
  `indirect_path = true` at its first diffuse vertex (the same `is_diffuse_surface` predicate every
  bounce is tested against), so a mirror or pane keeps its reflected or transmitted image in the
  direct part until a diffuse surface is actually scattered from; light bounced off a wall reached
  through glazing is indirect. The learned residual now refines the split picture as one prior with
  the total sample's features.
- **The guide grows to geometry, finish and shadow.** `Guide` adds the geometric normal, roughness,
  a stable material id (hash of the face's finish, coat, decor pictures, relief and optics in WGSL)
  and the primary-vertex shadow visibility Y40 already accumulates. `GpuPixel` grows from nine to
  eleven `vec4`s (176 bytes; 88 MB at the 500 000-pixel band cap, still inside the 128 MB binding).
  The edge stop multiplies the albedo, shading-normal and geometric-normal cosines (`SIGMA_NORMAL =
  32`, `SIGMA_GEOMETRIC_NORMAL = 8`), the depth residual, the roughness falloff (`SIGMA_ROUGHNESS =
  0.05`), the visibility falloff (`SIGMA_VISIBILITY = 0.05`) and an exact material-id stop.
- **The radiance stop has both ends written.** `SIGMA_RADIANCE = 0.1`: a 20 % step keeps
  `1 / (1 + 2²) = 0.20` of its weight (the old 0.4 kept 0.8), while a 2 % difference of ordinary
  noise keeps 0.96 so the variance-guided stop beside it still averages one surface.
- **The blend hands back the samples at the target error.** `blend_weight` is `1 - (t / r)²` above
  the target and zero at and below it, with `TARGET_RELATIVE_ERROR = 0.02` measured from the Y40
  matrix at 32 samples (studio still-life median relative error 3.7 %, ninetieth percentile 8.9 %):
  at the target the samples win, at the median error the filter weight is 0.71, at the ninetieth
  0.95. A broken error bar and a zero-spread black pixel still take the filter whole.
- **The level count is measured.** `LEVELS = 2` by default; `MAX_LEVELS = 3` stays the diagnostic
  ceiling (`--denoise-levels 0..3`, help names two as the default), and `denoise_pad_rows` follows
  `MAX_LEVELS`. The Y36 bench measures one level lowest on all four fixtures, but the owner's kitchen
  at the 32-sample working crop/full frame prefers two (27.40/28.665 dB against one's 26.72/27.932
  and the old default's 27.07/28.538), while two still beats the old render on every bench fixture.

## Measurements

- Y36 bench at 64 spp, old default against the new split filter (levels 2): interior
  `0.334051 -> 0.295109` RMSE, glossy `0.073066 -> 0.070746`, caustic `0.009016 -> 0.007542`, wood
  `0.002288 -> 0.001441`. At 32 spp levels 1/2/3 were measured on all four fixtures and recorded in
  `plan/notes/Y41.md`; level 2 was chosen as above.
- Kitchen-photo, scene camera, 160x120, 32 samples against a 512-sample raw reference: old default
  PSNR 28.538 / SSIM 0.8089; new default (level 2) 28.665 / 0.8169. The 80x60 crop at `40,30` is
  27.072 / 0.8401 before against 27.400 / 0.8534 after, compared 1:1 in
  `target/final/y41/compare-kitchen-crop-32.png`.
- Synthetic shadow step (`denoise::tests::a_shadow_step_on_a_uniform_wall_survives_the_split_filter_while_indirect_noise_averages`):
  raw edge 0.6375, direct-only 0.6391 (tolerance 98 % of raw), combined 0.6544 (95 %), indirect
  spread 0.0114 -> 0.0035 (more than half removed).
- Unit tests cover the blend at/below/above the target, the four new guide stops, the 176-byte
  pixel layout and the GPU read-back of the guide fields. `cargo xtask ci` is the gate.

## Consequences

- The default render pays two filtered frames (direct and demodulated indirect) instead of one, and
  the accumulator grows by 32 bytes per band pixel; the band cap keeps it at 88 MB.
- The learned residual weights were trained on the old single-buffer prior; on the stronger split
  prior the pass stays in the same class (measured in the note) rather than beating it on every
  count. The primary checkout folds this record's row, the `plan/map.md` anchor and the
  `CHANGELOG.md` line after the stream merge.
