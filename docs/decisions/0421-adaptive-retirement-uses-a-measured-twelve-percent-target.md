# 0421 — Adaptive retirement uses a measured twelve-percent target

Date: 2026-12-25
Status: Accepted; amends 0373 (retirement threshold only)

## Context

The retirement switch (ADR 0373) required the 1.5-sigma standard-error bar to fall under
`RETIRE_RELATIVE_ERROR / RETIRE_CONFIDENCE`, with `RETIRE_RELATIVE_ERROR = 0.01` and a floor of 32
samples. On the Y82 parity scene (`target/final/y82/etalon-parity.z3l`, 1920×1080, 12/6/8/12 bounces,
indirect clamp 10) not one pixel retired in a 64- or 128-sample run: the measured relative standard
error of a pixel's mean was about 22 % at 32 samples, 17.9 % at 64, 13.5 % at 128, 9.9 % at 256 and
still above 7 % at 512. The old 0.667 % bar was therefore unreachable, and `--no-retire` differed
from the default by nothing but a flag.

## Decision

- **The retirement target is 12 % of a pixel's mean, with the same 1.5-sigma confidence bound.**
  `denoise::RETIRE_RELATIVE_ERROR` moves from 0.01 to 0.12, so `RETIRE_ERROR_BAR` is 0.08. Both the
  host `denoise::retires` and the shader's `camera.denoise.w` receive that one constant; the shader
  already reads the bound from the uniform, and `MIN_SAMPLES = 32`, `RETIRE_CONFIDENCE = 1.5`,
  `--no-retire`, `Watch::min_samples`, the filter's blend target and the `--no-retire` switch are
  unchanged.
- **Retired pixels still stop inside the existing tile dispatch.** A manual experiment with a
  compacted active-pixel list (extra compaction pass and 1D dispatch after `MIN_SAMPLES`) was
  slower than the existing tiled shader with per-pixel early return: packing unrelated pixels
  destroyed the spatial coherence of path lengths inside a warp (128-sample etalon trace 28.96 s
  against 27.69 s at the same bar, and 512-sample 109.78 s against 98.06 s). The experiment was
  removed; the existing converged-tile compaction stays.
- **No format, metadata, CLI or document change.** The threshold is the one existing uniform
  constant; `--no-retire` remains the diagnostic switch.

## Measurement

On the RTX 5060 Ti, Vulkan, dev profile, single process, 1920×1080 parity scene at 512 samples:

| Mode | Wall s | Trace ms | Mean samples/pixel | Pixels retired | 8-bit mean luminance | PSNR vs full |
|---|---:|---:|---:|---:|---:|---:|
| `--no-retire` | 117.4 | 111 414.8 | 512.00 | 0.0 % | 82.361 | — |
| default (bar 0.08) | 103.9 | 98 061.6 | 349.58 | 74.5 % | 81.511 (−1.03 %) | 44.36 dB |

The retired render takes 11.5 % less wall and 12.0 % less trace time, saves 31.7 % of the pixel-
sample work, and keeps the raw linear means within 1.2 % of the full render (red 0.11401→0.11262,
green 0.10208→0.10089, blue 0.08796→0.08707). The residual mean shift is the optional-stopping bias
of a data-dependent bound on a heavy-tailed estimator, not a change to the sampler. A bar of 0.10
saved 27 % of the trace time but moved the raw mean by 2.65 % and the 8-bit picture to 39.24 dB; it
was rejected as a visible brightness shift. The opt-in GPU test
`early_retirement_stops_a_distribution_of_pixels_without_moving_the_picture_mean` renders the
stochastic two-board fixture at 96×72×64: 5 610 pixels retire at the floor, 969 between floor and
request, 333 complete all 64 samples, 44.5 % of samples are saved, the raw mean differs by +0.05 %
and the raw RMSE against the full render is 2.684 (47.27 dB).

## Consequences

- Default renders retire a genuine fraction of pixels on a real interior; `--no-retire` now makes a
  measurable difference, and the tests cover the retirement distribution (floor, middle and full
  counts) and the picture mean against a full run.
- Pixels with rare heavy-tail indirect events can still stop before a late spike, leaving a roughly
  one-percent average darkening at 512 samples; a lower bar reduces it at the cost of speed, and the
  threshold is one published constant to change if a later render mode wants an unbiased diagnostic
  over speed.
- `plan/map.md` already anchors `RETIRE_RELATIVE_ERROR` and `retires`; no new symbol or file enters
  the map, and the primary checkout records this decision in `CHANGELOG.md`.
