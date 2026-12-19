# 0336. A time budget splits direct and indirect light and stops on its limit

- Status: Accepted; implements Y21
- Date: 2026-12-18

## Context

The Render place asked for a fixed sample count, so a run could not be told to stop at a time budget:
1600x1200 costs about 10 s at 16 spp and 132 s at 320 spp, and the presets jump from 32 samples to
512. The tracer also accumulates one radiance buffer, so the à-trous filter treats noise on a mirror
or a diffuse bounce alike and either softens a board's decor or leaves bounce residue. The task's
shape is a time budget with clean direct/indirect separation: diffuse indirect light denoised apart
from direct light and remultiplied by its albedo.

## Decision

- **A time budget in seconds on the render request.** `final::Settings::with_time_budget(seconds)`
  accepts 0 (no limit, the default) to `MAX_TIME_BUDGET_SECONDS = 3600`, refusing a non-finite or
  out-of-range value as `FinalError::TimeBudget` naming the field and both ends. The tracer's loop
  checks `Instant::elapsed` after each whole sample and after at least one sample, so a budget run
  finishes cleanly on the samples it has, still cancellable at every sample boundary. `Progress`
  reports the samples taken; `Accumulation::samples_taken` carries them to `Pictures::new`, whose
  `samples_taken()` the shell (`Stage::Done(run.done)`) and the CLI report. `Request` and the scene
  document are unchanged.
- **Split transport alongside the total sum.** The integrator keeps its existing `radiance` sum and
  filter path untouched, so a run with no budget (`Watch::budget = None`) is the picture of before
  byte for byte. Alongside it the shader accumulates `direct` (emission seen at bounce 0 and direct
  light at bounce 0, plus paths whose first bounce is specular/transmissive) and `indirect` (every
  contribution after a diffuse first bounce, classified by `material.transmission <= 0.01 &&
  metallic <= 0.01 && roughness >= 0.35`), with their own sums and squares in `GpuPixel` (128 bytes,
  half a million pixels per band). The sum of the two equals the total per pixel; a budget run
  filters them apart: the direct frame with the ordinary filter, the diffuse indirect frame
  demodulated by the primary albedo (`denoise::Frame::demodulate` divides mean and variance by the
  clamped reflectance in 0.02..=1, flattens the guide's albedo and widens the signal stop to
  `DEMODULATED_SIGNAL_SIGMA = 3.0`), filtered, and multiplied back by the same albedo. The learned
  pass of Y20 refines each part when enabled. `Accumulation::single()` keeps the single-buffer
  picture of the same accumulation so a test compares the two at one sample count and wall clock.
- **Decor contrast.** Demodulating the indirect radiance by albedo and multiplying it back after
  filtering keeps a board's grain that a single-buffer filter blurs: measured on a synthetic band
  fixture, the pattern contrast is 0.0114 of the true 0.0120 with the demodulated filter against
  0.0076 for the single buffer (`denoise::tests::the_demodulated_filter_keeps_a_decor_contrast_the_single_filter_blurs`).
- **Surfaces.** One `Time budget` `Scrub` row in the Frame card beside Samples, unit `s` outside,
  0..=3600 seconds, default 0, clamped in `Settings::clamp`; CLI `--time-budget <seconds>` on
  `render` and `render-batch` (plus manifest `time_budget`), with out-of-range values refused by
  name; labels are `crates/text` messages and no prose is added.

## Measurements (2026-12-18)

Against a 512-sample reference, single-buffer wavelet vs the split filter of the same accumulation,
on the eight-bit display picture:

- Two boards with pale side and back walls (fixture for the in-tree device test), 128x96, with
  the variance-guided filter and 30 % studio: 16 spp PSNR 46.47 -> 47.44 dB, SSIM 0.9843 -> 0.9847;
  32 spp PSNR 44.24 -> 48.42 dB, SSIM 0.9803 -> 0.9871.
- Owner's `kitchen-photo.z3l` through the scene camera, 160x120: 16 spp PSNR 27.43 -> 27.73 dB,
  SSIM 0.8324 -> 0.8456; 32 spp PSNR 28.98 -> 29.04 dB, SSIM 0.8601 -> 0.8662.
- A budget of zero seconds takes one sample and reports it; a 0.0001 s budget on a 4096-sample
  request ends early with the taken count in `Pictures::samples_taken()` and in the last published
  snapshot; a request with no budget is the wavelet path (`Frame::denoise`) byte for byte.

## Consequences

- The budget is a property of the run, not of the document; a late-arriving budget does not touch
  the scene file or its schema.
- The split path costs two extra à-trous passes (or two neural passes when Y20 is on) on a run that
  names a positive budget, and no extra memory on a fixed-count run beyond the larger accumulator
  (128 bytes per band pixel, bands halved to keep the binding under 128 MB).
- `ui` and `final` keep the cap 3600 in two places because `ui` does not depend on `wgpu`; an app
  test asserts they agree.
