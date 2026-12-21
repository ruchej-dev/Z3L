# 0348 — A photon map gathers diffuse indirect light at low sample counts

Date: 2026-12-19
Status: Accepted; prototype for Y26

## Context

Glossy metal, glass and caustic paths stay noisy at 32 samples even with clean diffuse light. The
tracer's shadow rays treat a glass pane as an occluder and a point light is a delta, so a light seen
through glass contributes no next-event estimate and no BSDF sample at a useful rate: the path
tracer's caustic is missing or rare while a catalogue plate waits for samples. Path guiding (Müller
2017) and photon mapping (Jensen 1996) are the two older families the owner pointed at.

The integrator already spends the WebGPU default of 8 storage bindings per stage: faces, nodes,
Sobol directions, the energy table, decor texels, decor entries, emitters in group 0 and the pixel
accumulator in group 1. A photon grid has no binding to live in.

## Decision

- **Photon mapping, chosen in `plan/notes/Y26.md`:** a photon pass runs once before the image samples
  and stores flux in a dense world-space grid over the frame's bounds; the image path still adds the
  direct next-event estimate at a diffuse surface, adds the gathered diffuse estimate and ends the
  path there. Glossy metal and glass still scatter and continue, and see the photon-mapped diffuse
  surfaces. Light sampling at those surfaces skips the BSDF-competition weight (`direct_only`) because
  the path no longer continues to collect the complement.
- **The grid and its caps:** `Settings::with_photon_map(bool)` (off by default),
  `with_photon_count(u32)` (1024..=1 048 576, default 131 072) and `with_photon_resolution(u32)`
  (4..=32 cells along the longest side, default 16). Hostile counts and resolutions are named
  `FinalError::PhotonCount` and `FinalError::PhotonResolution`; the grid is at most 32³ cells of
  16 bytes (512 KB) and the count caps the photon pass work.
- **Emission, scattering and storage:** photons are emitted on the GPU from point lights, rectangular
  lights and the key light by emitted-power class shares, sampled cosine-weighted for a rectangle and
  uniformly over a sphere for a point light. They scatter through the shared BSDF code, and the pass
  stores flux at every diffuse hit after the first scattering event (the direct first hit is the image
  path's own NEE). Flux is quantised to fixed point per channel, scaled from each channel's total
  emitted flux to 2²⁶, and summed into cells with integer `atomicAdd`; the sums are exact and
  independent of thread order, and each photon's seeds come from its index, so a fixed seed is
  deterministic.
- **Gather:** a diffuse hit sums the 3×3 cells around it on the two tangent axes of the dominant face
  axis with a normalized quadratic B-spline kernel, decodes the flux with the same scale and divides
  by the cell cross-section `h²` to get irradiance; multiplying by the diffuse BRDF finishes it.
  Clamped cell coordinates keep a surface sitting on the grid's minimum corner from losing the half
  of its photons whose hit position lands a ULP below the corner.
- **Storage:** decor texels and entries merge into one `decor_data` buffer (binding 5), the photon
  grid is binding 6 as an atomic storage buffer, and emitters stay at binding 7. The scene bind group
  layout keeps its 8-binding budget and no new texture or pipeline is needed beyond the second entry
  point in the same WGSL module.
- **Surfaces:** the CLI reads `--photon-map`, `--photon-count <n>` and `--photon-resolution <cells>`
  on `render` and `render-batch` and carries them through the batch manifest. This prototype adds no
  window control; the Render place passes its existing settings with the photon map off.

## Measurement

- **In-tree device fixture** (`crates/final/src/device_tests.rs`
  `a_photon_map_cleans_the_glass_caustic_at_thirty_two_samples`: matte floor, glass ball, brushed metal
  ball, rectangular window, 64×48): against the converged reference (256 samples, 1 048 576 photons,
  resolution 32) the raw 32-sample RMSE falls from 0.07206 with the switch off to 0.02861 with the
  default 131 072 photons and resolution 16 — 2.5× lower. The fixture's mean radiance rises from
  0.07288 to 0.08099 (reference 0.08114) because the caustic the off path cannot reach is present.
- **Determinism:** two renders of the fixture with the same seed and count are bit-for-bit equal; an
  off render with the count and resolution varied over their ranges gives byte-identical PNG bytes,
  and a frame with no emitter stays off byte for byte even with the switch on.
- **Two-plate checks against a CPU Monte Carlo:** the photon estimate matches the reference within
  ~1 % on a diffuse two-plate field and ~4 % on a multi-bounce field; the path tracer of before
  under-reports the same field by ~3 % because a rectangle between surfaces absorbs rays that the
  photon pass lets pass through (a recorded consequence below).

## Consequences

- The prototype maps point lights, rectangular lights and the key light. Emitting faces and the
  uniform environment do not emit photons; a scene lit only by them has no active map and keeps the
  path, but in a mixed scene the diffuse indirect share of those sources is not photon-mapped.
- The world grid has no normal restriction at gather; a very close pair of surfaces in one cell shares
  flux, which the resolution control trades against memory.
- A rectangle between two surfaces is not an occluder for photon rays, unlike a BSDF path that
  terminates on its emitting face. Per-light accumulation (Y27) and a Render-place control are left
  for later tasks.
- The 8-binding budget is full: any further storage buffer needs another merge, as this change merged
  the two decor arrays into one.
