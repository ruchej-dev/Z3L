# 0414. Resuming a full render continues its pinned accumulation

- Status: Accepted
- Date: 2026-12-24

## Context

The owner renders a picture at a modest sample count, changes only the sample count to a larger
number (for example 32 to 64) and asks Render again. The tracer always started from sample zero,
so it threw away the 32 samples that were already valid and traced 64 new ones. The render
worker already persists between requests (Y66) and reuses its scene and run caches (Y67), and
the sample loop is deterministic in the sample index and the per-pixel accumulator, so a
continuation is possible without changing a single sample's arithmetic.

## Decision

- **One pinned accumulation in `Tracer`.** `PinnedRun` holds the band accumulators (including
  per-pixel `sum.w` counts, guides, second moments, direct/indirect parts and light-mix channels),
  the reservoir ping-pong records in the mix buffers, the photon grid, the scene bind groups and
  the global `samples_taken` count. It is separate from the ordinary `RunCache`, so a draft,
  preview or overlay at another `RunKey` never evicts it. The pin is in memory only (no disk
  cache across app restarts or invocations).
- **Exact transport fingerprint.** `TransportKey` compares the geometry, material and light
  revisions, the camera, the effective lighting and environment map, request width/height and
  frame/window rectangle, bounces, sample clamp, spectral switch, volume, photon-map switch
  count and resolution, reservoir switch/light count, light-mix channel count and ids, retire
  switch and minimum samples. Exposure, Look, Denoise strength/levels and the learned pass are
  deliberately absent: they only re-filter or re-tone the kept sums.
- **Resume semantics.** With `Watch::resume` on and an equal fingerprint: a target above the
  kept count continues the sample loop from `samples_taken` (its index keeps its Sobol seed,
  retirement, reservoir parity and mix channels; the photon pass is skipped and its preserved
  grid reused) and progress starts at the kept count and advances to the target; a target at or
  below the count performs no trace and re-filters the kept sums, reporting the accumulation's
  own sample count in `Accumulation` and the requested target in progress. A changed transport
  input, a missing pin or a pin that does not fit `MAX_PINNED_BYTES` starts fresh from sample
  zero. A cancel or failure drops the pin because the accumulator may be part-way through a
  sample; a fresh start on a reused run cache clears the reservoir records before sample zero.
- **Scope.** `Settings::with_resume` is off by default and turned on by the Render place's
  `render_settings` for explicit full renders (including a live pane's Render action). Drafts,
  progressive previews and the quick-render overlay use the preview paths with resume off and do
  not duplicate or evict the pinned state. `Tracer::last_resumed_from` and
  `Tracer::last_samples_traced` expose the decision to tests.

## Consequences

- Raising Samples from 32 to 64 traces 32 samples instead of 64 and equals an uninterrupted
  64-sample render bit for bit, including early retirement, reservoir, light mix and photon-map
  modes; changing only exposure/Look/Denoise/learned settings reloads no accumulator.
- One full-resolution accumulation may stay alive between renders (up to `MAX_PINNED_BYTES` =
  1.5 GiB, the same ceiling as the light-mix and reservoir caps; larger runs render normally but
  are not pinned).
- The render place's status strip shows the continued count to the new target and saved metadata
  reports the target sample count.

## Related

- [0371](0371-a-spectral-mode-and-sixteen-bit-output-complete-the-colour-pipeline.md),
  [0396](0396-render-batch-targets-follow-the-mode-and-tiles-partition-each-band-evenly.md) and
  `docs/performance.md` §1.17 for the tracer caches and batch scheduler this builds on.
