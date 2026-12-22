# 0397. Render batch targets follow the render mode and tiles partition each band evenly

- Status: Accepted
- Date: 2026-12-22

## Context

Y65 split every sample into adaptive square tiles with a single 8 ms default target, one submission
in flight and one completion wait per tile. On the RTX 5060 Ti (dev profile) that cost about 54 %
of the single-tile-per-band throughput (0.72 vs 1.58 Msample-px/s in the Y65 probe) and the first
880 × 600 demo picture grew from 48.9 ms to 1485.7 ms against its 150 ms budget. The 8 ms target
was below the time one 64 px tile needs on the heavy etalon scene (8–10 ms), so the scheduler
stayed at its small-tile floor; its tile side also changed per row strip from a mix of full and
remainder tiles, and adapting on the partial remainder strips made the size oscillate.

Y70 re-measured the 4/8/16/32/64 ms targets on the same `etalon-scene.z3l` (1568 × 863, 6 samples,
24 bounces, no denoise, dev profile, RTX 5060 Ti). The single-tile-per-band baseline was
**1.41 Msample-px/s** (historical Y65 note 1.58). Measured with the Y70 scheduler:

| Target | Batches | p50 ms | p95 ms | p99 ms | max ms | Wall s | Msample-px/s |
|---|---|---|---|---|---|---|---|
| 4 ms | — | — | — | — | — | — | lowest (sub-tile floor) |
| 8 ms | 2226 | 8.31 | 10.08 | 10.88 | 12.83 | 17.36 | 0.47 |
| 16 ms | 967 | 9.12 | 14.31 | 18.33 | 21.81 | 9.11 | 0.89 |
| 32 ms | 460 | 15.15 | 25.48 | 29.96 | 33.98 | 7.43 | 1.09 |
| 64 ms | 239 | 25.16 | 44.38 | 52.82 | 53.48 | 6.47 | 1.25 |
| 128 ms | 119 | 41.19 | 95.67 | 105.65 | 114.22 | 6.10 | 1.33 |
| 256 ms | 66 | 78.88 | 137.13 | 155.11 | 155.11 | 5.91 | 1.37 |
| single tile/band | 18 | 297.52 | 371.29 | 371.29 | 371.29 | 5.76 | 1.41 |

The conflict is real: a batch small enough for a ≤16 ms p95 occupies only a fraction of the
device's SMs (a 64–100 px tile is 130–300 warps against the ~1700 warps full occupancy needs), so
one target cannot both bound every batch to 16 ms and restore full-render throughput. Y65's note
already named this; Y70 measured whether multi-in-flight would cure it. Eight submissions in flight
on the same compute queue did not overlap tile execution (the per-tile intervals stayed at the
single-tile time and the added queue depth only made cancellation drain longer), and a submission
with several dispatches is serialised by the queue's storage dependencies; both were rejected.

## Decision

1. **Batch targets are per render mode.** `crates/final/src/gpu/mod.rs` exports
   `INTERACTIVE_BATCH_TARGET = 8 ms` (480 px / 4-sample camera draft, short batches for a moving
   camera), `PROGRESSIVE_BATCH_TARGET = DEFAULT_BATCH_TARGET = 16 ms` (the Balanced preview band,
   measured p95 14.33 ms ≤ 16 ms), and `FINAL_BATCH_TARGET = 256 ms` (an explicit final render, the
   adaptive tile grows to the ~400 px size that restores 1.37 vs 1.41 Msample-px/s (97 % of the
   single-tile baseline, 87 % of the historical 1.58). `Settings::batch_target` defaults to the final target for explicit
   renders and the preview paths override it by `WorkKind` (`preview_batch_target`).
2. **The initial tile scales with the target's square root** of the 8 ms reference (64 px at 8 ms,
   90 px at 16 ms, 362 px at 256 ms), quantised to the 8 px workgroup and clamped to
   48..8192 px, so the first sample is already near its mode's target instead of growing from the
   preview's floor.
3. **Each band is partitioned into near-equal tiles** (`tile_grid`): ceil division gives
   `ceil(width / side)` columns of `ceil(width / columns)` px and the same for rows, so a
   1568 × 318 band at 256 px becomes seven 224 × 159 tiles rather than full tiles plus a thin
   62 px remainder strip that cannot occupy the device. The grid covers the band exactly once.
4. **One side is chosen per sample and adapted once per sample from the slowest tile** (with the
   target-scaled hard threshold `max(22 ms, 2 × target)` and the existing plateau floor), not per
   row strip: row strips vary in scene content and adapting on partial strips oscillated the size.
5. **Cancellation is polled in 8 ms slices while waiting for a tile** (`wait_tile`). A 256 ms final
   tile therefore answers a cancel inside the 50 ms budget without any pause on the render path;
   a cancelled wait returns before progress advances or any checkpoint publishes, so no partial
   sample is ever announced or published. The Y65 single-in-flight submit/wait and no-partial
   sample rules stand; previews and final keep the Y64 no-pause path and Y66 latest-wins worker.

## Consequences

- `crates/final/src/gpu/mod.rs`: new mode target constants, `tile_grid`, `wait_tile`,
  `observe_sample` semantics, scaled initial tile; `BatchScheduler` fields/adaptation keep the
  hard threshold relative to the target.
- `crates/final/src/job.rs`: `Settings::with_batch_target`/`batch_target`; `job::run` passes the
  setting to `Watch::batch_target`.
- `app/src/render_place.rs`: `preview_batch_target` sets the Interactive/Progressive targets on
  the persistent worker's preview settings; the explicit final keeps the job default.
- `crates/final/src/lib.rs`: re-exports the three target constants.
- Tests: scheduler scaled initial/bounds and mode constants, `tile_grid` exact coverage without a
  thin remainder, timed-wait source check, Settings target default/override, preview mode target
  mapping; the Y65 seam/cancel/partial-publication and Y66 stale/worker tests remain unchanged.
- `docs/performance.md` §1.15 records the measured table, first-frame/draft/budget probes, heavy
  final-target cancel and the rejected multi-in-flight/larger-in-flight variants.
