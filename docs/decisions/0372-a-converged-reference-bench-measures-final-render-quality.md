# 0372 — A converged reference bench measures final-render quality

Date: 2026-12-21
Status: Accepted

## Context

The device tests check single effects with analytic expectations, and the final render has no
standing measurement of how far a normal working render is from a converged picture. Regression in
the tracer, the filter, the photon map or a light would only be noticed if a fixture happened to
assert that exact effect. Y36 asks for a small in-tree reference bench with stated RMSE/PSNR and
thresholds, a refresh procedure, and deliberate-change checks that prove the metric responds.

## Decision

- **Four small fixtures, one stored converged reference each.** `device_tests.rs` carries
  `bench_fixtures()` at 32 × 24 pixels: `interior-daylight-glass` (floor, tinted glass pane, bright
  rectangular window), `glossy-metal-lacquer` (metal and coated spheres on a dark floor),
  `caustic-through-pane` (the glass-ball/window/metal-ball photon fixture) and `wood-and-parquet`
  (procedural wood-grain wall and parquet floor). Each reference is embedded at compile time from
  `crates/final/assets/bench/<name>.f32`: row-major little-endian linear RGB `f32` triples,
  rendered at `BENCH_REFERENCE_SAMPLES = 2048` for the path-traced references and 1024 samples with
  the photon map at its count/resolution caps for the extra photon estimate
  (`caustic-through-pane-photon.f32`).
- **Converged means no early retirement.** `Watch` gains `min_samples` (default
  `denoise::MIN_SAMPLES`), carried through `Quality` to the shader's `denoise.x`. The refresh run
  sets it to the request's sample count, so every pixel takes every reference sample instead of
  retiring at the variance threshold. The default run keeps the old value and behaviour exactly.
- **Metrics live in `denoise.rs`.** `error_metrics(picture, reference)` returns
  `ErrorMetrics { rmse, psnr }`: RMSE over all RGB samples in linear radiance and
  `20 log10(peak / rmse)` with `peak` the largest reference channel; mismatched or empty pictures
  are `FinalError::MetricLength`. `lib.rs` re-exports it. The working bench renders at
  `BENCH_SAMPLES = 64` with the normal final filter and checks per-fixture RMSE limits
  (`interior 0.45`, `glossy 0.12`, `caustic 0.03`, `wood 0.01`), printing the measured RMSE and PSNR
  for each fixture.
- **Deliberate changes are checked against the metric.** The second test verifies that denoise off
  raises the caustic RMSE above the filtered picture, zeroing the interior's only light raises its
  RMSE sharply, and switching the photon map on on the caustic fixture lowers its distance to the
  stored photon-map estimate (the main reference remains the path-traced truth: the photon map's
  own kernel bias is why the extra estimate exists).
- **Refresh procedure.** Run
  `Z3L_BENCH_REFRESH=1 cargo test -p final --lib refresh_bench_reference_images -- --ignored --nocapture`
  to rewrite all five `.f32` files under `crates/final/assets/bench/`; then run the bench test and
  `cargo xtask ci`, and commit the refreshed files with a note of why the references moved. The
  ignored refresh test refuses to write unless the variable is set.
- **No timing dependency.** Every check uses sample counts, pictures and fixed seeds only; the
  report is lines printed by the `--nocapture` test run.

## Measurement

- Current tree at 64 spp against the stored references:
  `interior-daylight-glass` RMSE 0.334051, PSNR 32.28 dB (limit 0.45);
  `glossy-metal-lacquer` 0.073066, 31.29 dB (limit 0.12);
  `caustic-through-pane` 0.009016, 35.39 dB (limit 0.03);
  `wood-and-parquet` 0.002288, 34.39 dB (limit 0.01).
- Deliberate changes: caustic raw (denoise off) RMSE 0.011101 against filtered 0.009016; interior
  with the window off RMSE 4.178992 against baseline 0.334051; caustic with the photon map on
  RMSE 0.020423 against the photon estimate where the path renderer is 0.069621 away.

## Consequences

- The references are GPU-computed linear floats; they stay small (9 216 bytes each, five files) and
  are the measured state of this tree. A deliberate geometry, material, filter or estimator change
  that moves a picture beyond its threshold requires a refresh whose note names the reason.
- The working bench measures the final filtered picture (the product a person saves), so the
  filter's edge bias is part of the metric; the interior and glossy limits reflect that bias, and
  denoise-off is checked separately where the filter helps.
- The photon estimate is an extra file for one fixture, not a second reference class for the whole
  bench; the path-traced reference remains the quality truth.
- The primary checkout adds this ADR's row in `docs/decisions/README.md`, the `plan/map.md` anchors
  and the `CHANGELOG.md` line after the stream merge.
