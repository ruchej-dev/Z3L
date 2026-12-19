# 0346 — A diffuse irradiance cache fills a world grid before the image samples

Date: 2026-12-19
Status: Accepted

## Context

The final tracer's diffuse indirect light is one cosine-hemisphere continuation per pixel per
sample: a matte room at 32 samples is noisy in the indirect part while its direct light from a
window or lamp is comparatively clean. The owner asked for the irradiance-cache idea (Ward 1988,
final gathering) applied to our own tracer: compute smooth diffuse irradiance once at world-space
points and interpolate it for diffuse indirect shading, while glossy and specular paths stay on raw
path tracing.

## Decision

- **A run setting, off by default.** `final::Settings` gains `with_irradiance_cache(bool)` and
  `with_cache_resolution(u32)` in [`MIN_CACHE_RESOLUTION`](../../crates/final/src/lib.rs)
  (4) to [`MAX_CACHE_RESOLUTION`](../../crates/final/src/lib.rs) (32) cells per side, default 16 and
  off. An out-of-range resolution is `FinalError::IrradianceCache`, naming the field and both
  bounds. With the cache off the tracer takes its old path and draws the same bytes; a camera
  draft never enables it.
- **The grid is world-space frame data, not document data.** `layout::cache_table` casts a coarse
  primary-ray sweep over the requested window through the frame's BVH and keeps the visible
  diffuse hits (`transmission <= 0.01`, `metallic <= 0.01`, `roughness >= 0.35`), one
  representative point per voxel closest to that voxel's centre. Each entry carries position, a
  unit normal, validity, radius and an RGB sum of incoming cosine-average radiance (`E / pi`) with
  its sample count. The grid is a dense `nx * ny * nz` table over the frame's bounds, capped at
  `MAX_CACHE_RESOLUTION³` cells.
- **Fill once per render on the GPU.** The cache region is appended after the emitters table in
  the existing emitters storage buffer, whose binding becomes read-write; no ninth storage binding
  is added. Before the first image sample, one thread per occupied cell traces
  `CACHE_FILL_SAMPLES = 512` cosine-sampled paths from its point in one dispatch (`fill` in
  `shader.wgsl`) and writes the average into its own entry without atomics.
- **Interpolate only diffuse first bounces.** The path loop is extracted into `trace_path`; at
  bounce zero a diffuse `sample_bsdf` pick looks up the 2x2x2 cells around the hit, weights their
  values trilinearly by cell-centre position and by the squared normal agreement, rejects
  normals below `0.8` or points outside a cell's radius, and replaces the continuation with
  `throughput * scatter.weight * cached`. A miss, a glossy or specular pick, a transmissive surface
  and every cache-off run continue the raw path unchanged, so edges and decor contrast (the albedo
  is the same `scatter.weight`) stay sharp.
- **Surfaces.** The Render place's Frame card carries a `Light cache` checkbox row and a
  `Cache cells` `Scrub` row (4..=32, disabled with a visible reason while off), the CLI carries
  `--irradiance-cache` and `--cache-resolution <cells>` on `render` and `render-batch`, and the
  place passes both only to a final render, never to a camera draft.

## Measurements (2026-12-19)

- Owner's `kitchen-photo.z3l` through the scene camera at 160 × 120, 32 samples against a
  256-sample reference: raw relative error 0.27558 cache off, 0.09191 cache on; high-pass decor
  detail RMS 0.09838 in the reference, 0.22427 off, 0.09579 on.
- In-tree closed shadowed room fixture (64 × 48, 32 samples against a 1024-sample reference): raw
  relative error 0.4519 off, 0.3605 on; the paint edge ratio 6.45 reference, 6.55 on (14.27 off);
  mean 5.63 off, 5.59 on, 5.53 reference.
- A cache-off run with the default and minimum resolutions is bit-identical; a zero/33/`u32::MAX`
  resolution is refused by name.

## Consequences

- The cache costs one fill pass at the first sample (512 paths per occupied cell; a few hundred
  visible cells on a room) and one extra storage reservation of `MAX_CACHE_RESOLUTION³ × 48`
  bytes (1.6 MB) on the frame upload; image samples then read a few `vec4`s per diffuse bounce.
- The grid is one point per voxel: irradiance varying faster than the cell size, or a sharp
  occlusion discontinuity on a surface whose normal does not change, can only be resolved by the
  resolution setting or falls back to raw tracing where no entry matches.
- A cache-on render is deliberately biased by spatial interpolation and by its frozen per-cell
  fill; it is a default-off quality option for low-sample diffuse pictures, not a different
  estimator of the same samples. The fog of deep glossy and glass paths is unchanged.

## Related

- [0336](0336-a-time-budget-splits-direct-and-indirect-light-and-stops-on-its-limit.md) — the
  direct/indirect split that classifies diffuse first bounces.
- [0345](0345-a-portal-is-an-aperture-that-samples-a-window-light.md) — the previous cleaning of
  the kitchen window's light.
- [`crates/final/src/gpu/layout.rs`](../../crates/final/src/gpu/layout.rs) — `CacheGrid`,
  `cache_table`, `CACHE_FILL_SAMPLES`.
- [`crates/final/src/gpu/shader.wgsl`](../../crates/final/src/gpu/shader.wgsl) — `cache_lookup`,
  `trace_path`, `fill`.
