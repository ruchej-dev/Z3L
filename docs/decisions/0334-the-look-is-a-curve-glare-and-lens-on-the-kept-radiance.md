# 0334. The look is a curve, glare and a lens on the kept linear radiance

- Status: Accepted; implements Y22
- Date: 2026-12-18

## Context

The final render ended in one curve — Narkowicz's ACES fit — and an exposure stop, and nothing else.
The owner's reference picture (2026-12-18) showed that a large share of the perceived photographic
quality is warmth, contrast, soft highlight glare and lens character rather than noise alone. The
render place already keeps the linear snapshot after a run (`Y12`, `Y23`), so grading it costs no
samples; the document, the scene file and the tracer's radiance are not part of this decision.

## Decision

- **One `Look` value in `crates/final/src/look.rs`** carries the curve, white balance, glare and
  lens numbers, validated at construction by `FinalError::Look` (field name and both bounds in the
  sentence). The defaults are exactly neutral and the tone map calls the old `Image::to_rgba8` path
  byte for byte when every stage is neutral, so a render with no look named is today's picture.
- **Order of stages:** white balance and exposure on linear radiance; thresholded glare added to
  linear radiance; the curve; contrast and saturation in display-referred values; vignette and
  chromatic fringing on the display buffer; the sRGB transfer function and eight bits.
- **Curve:** `Filmic` is today's Narkowicz ACES fit; `Agx` is an AgX-like curve — the AgX inset
  matrix, base-2 log clamped to -10..6.5, smoothstep contrast, a 2.2 power and the outset matrix —
  monotone and bounded in zero to one, rolling highlights off more slowly than the fit.
- **White balance:** temperature in kelvin from 2000 to 12000 (neutral 6500) and green-magenta tint
  from -100 to 100 percent (neutral 0). The black-body RGB is the published Tanner Helland fit,
  divided into the neutral temperature's own RGB so 6500 K is exactly one; raising the temperature
  warms the picture, positive tint pushes towards magenta.
- **Glare:** strength 0..=100 percent (default 0, off), threshold 0..=16 linear radiance (default 1),
  radius 1..=64 pixels (default 16). Only luminance above the threshold contributes, proportionally
  to the excess, so pixels at or below it contribute nothing and blacks are never lifted. The
  blurred buffer is the coarse grid of at most 256 pixels a side with a separable Gaussian of
  `radius / stride`, sampled bilinearly back onto the image; deterministic in the host.
- **Trims and lens:** contrast 50..=150 percent and saturation 0..=200 percent (defaults 100), around
  display mid-grey 0.18 and Rec. 709 luminance; vignette 0..=100 percent, a smoothstep from 0.35 to
  the corner; chromatic aberration 0..=100 percent, a radial red/blue resample of at most one
  percent of the radius at full strength. Off by default.
- **Where the numbers live:** the same numbers are fields of `ui::render_page::Settings` (clamped in
  `Settings::clamp` to the page's own constants), the `Look` card in the Render place's rail beside
  Save, the `render` and `render-batch` CLI flags (`--look-curve`, `--temperature`, `--tint`,
  `--glare`, `--glare-threshold`, `--glare-radius`, `--contrast`, `--saturation`, `--vignette`,
  `--aberration`), and `crates/final::Look`. The shell keeps the look beside the kept pair: a change
  re-tones the shown snapshot and the next Save without tracing a sample, and the displayed pixels
  and the saved PNG share one `to_rgba8_with` path. The scene document and its schema do not change.

## Consequences

- A render's cost is unchanged: the look is host post-processing on the linear image; a 16 MP plate
  pays the glare blur only when glare is on and the chromatic resample only when aberration is on.
- The page and `crates/final` keep the same bounds in two places because `ui` does not depend on the
  `wgpu`-bearing final crate; an app test asserts the two constants agree field by field.
- A future look that needs a second curve or a 3D LUT extends `Look`; the file format and the
  tracer's radiance stay as they are.
