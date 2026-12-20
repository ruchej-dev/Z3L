# 0366 — A photon map is production quality with a normal-aware compact hash grid

Date: 2026-12-20
Status: Accepted; supersedes the prototype limits of [0348](0348-a-photon-map-gathers-diffuse-indirect-light.md)

## Context

[0348](0348-a-photon-map-gathers-diffuse-indirect-light.md) proved a photon map behind
`Settings::with_photon_map`: a dense world grid over the frame bounds with 16 bytes per cell,
photons emitted only from point lights, rectangular lights and the key light, and a 3×3 B-spline
gather with no normal restriction. Three things kept it a prototype: a dense table paid for empty
cells whenever the frame bounds were large and thin, a cell shared flux between perpendicular or
facing surfaces (a floor and a wall at their junction, or the two faces of a close pair of plates),
and a scene lit only by emitting faces or an HDR environment had no photon source at all. The owner
wants noise cleaned at the tracer itself rather than by the denoiser, and the tracer already applies
adaptive sampling — a pixel that has taken enough samples and reports a small enough relative error
from its own mean and variance retires early (`crates/final/src/denoise.rs::retires`, transcribed in
the shader's `retires`).

## Decision

- **Adaptive sampling is the combination, not path guiding.** The photon map feeds the same sample
  sums the tracer's existing per-pixel retirement reads, so the adaptive sampling already in the
  integrator now stops converged pixels sooner; path guiding and its learned SD-tree are ruled out
  for this task. The measured raw error energy (RMSE²) on the glass-ball fixture falls 6.3× at 32
  samples, which is the variance the retirement threshold sees.
- **A compact normal-aware hash grid.** Binding 6 is an open-addressing hash table keyed by a cell
  code and one of six axis-and-sign normal bins, with five words per entry (key, fixed-point flux in
  three channels, count). A cell code is 8 bits per axis and a key is one-based so zero means an
  empty bucket; the table holds twice the largest possible key count
  (`cells × 6 × 2`, rounded to a power of two), so a photon always finds a slot independent of
  thread order and the table is sized by the resolution, never by the photon count. Flux additions
  are integer `atomicAdd`s and the table is cleared by the device's zeroed allocation, so output is
  exactly deterministic; the gather visits the nine tangent cells and the compatible bins in a fixed
  order, reading each aggregate once.
- **Normal weighting.** Each photon is stored under the axis-and-sign bin of its shading normal. A
  gather accepts a bin only when the cosine between the bin's axis and the receiver normal is
  positive, and weights it by that cosine divided by the receiver normal's largest absolute component
  (clamped to one). An axis-aligned floor and wall therefore carry weight one for their own bin and
  zero for each other's, while a curved surface blends smoothly across neighbouring bins. This is
  the fix measured on the two-plate corner fixture.
- **Emission from emitting faces and the HDR environment.** Two more classes join the point,
  rectangle and key classes, each carrying its share of the deterministic photon draw by emitted
  luminance: an emitting-face photon samples a face through the existing alias table, a uniform point
  on its triangle, a side and a cosine direction about the face normal, and carries
  `emitted · area · π / (N · p_class · share)` (double for a two-sided face); an environment photon
  samples a direction and texel through the HDR map's existing alias table and carries
  `L · 4R² / (N · p_class · p_env(d))` from a square beam of side `2R` perpendicular to that
  direction over the frame bounds, so the beams cover the scene without converging at its centre.
- **Caps and refusals.** `with_photon_count` keeps its 1024..=1 048 576 range and
  `with_photon_resolution` its 4..=32 range, both refused by name from `photon_setup` itself as well
  as the settings constructors (`FinalError::PhotonCount`, `PhotonResolution`). The hash table's
  byte count is checked against `MAX_PHOTON_BYTES = 16 MiB` before any allocation and a request past
  it is `FinalError::PhotonMemory`; at the resolution cap the table is 10 MiB. The switch-off path is
  byte-identical: the photon fields never reach the integrator's path and the inactive buffer is one
  dummy word.

## Measurement

- **Glass ball and window** (`a_photon_map_cleans_the_glass_caustic_at_thirty_two_samples`, 64×48,
  32 samples against a 256-sample converged reference): raw RMSE `0.072060` off -> `0.028615` on
  (2.52× lower; error energy 6.35× lower), means `0.072875` -> `0.080990` against `0.081136`.
  Repeated renders are bit-identical and the switch-off PNGs are byte-identical across the count and
  resolution ranges.
- **Two-plate corner** (`a_normal_aware_photon_kernel_keeps_a_floor_and_a_wall_apart`, 48×36, 32
  samples against a 256-sample path-traced reference of RMS `0.177948`): RMSE `0.005710` off,
  `0.007196` on at resolution 16, and `0.009671` on at resolution 4 (the coarse grid where the floor
  and wall share cells most) — the normal bins keep the junction without a bright seam.
- **Emission sources** (`a_photon_map_emits_from_emitting_faces_and_an_hdr_environment`): an
  emitting-face-only scene is deterministic and changes the 8-sample picture; a uniform white HDR
  environment map gives mean `0.915275` off against `0.916207` on at 32 samples (0.1 % apart), so the
  environment photon flux neither swallows nor doubles the map's radiance.

## Consequences

- The table is sized by `cells × 6 × 2` buckets of 20 bytes; at the 32-cell resolution cap that is
  10 MiB, independent of the photon count, and a resource-constrained adapter can lower the
  resolution or keep the switch off with no change to the old path.
- Six axis-and-sign normal bins are coarser than a per-photon normal stored in full: a tilted
  receiver gets an approximate cosine blend between the dominant bin and its neighbours instead of
  the exact dot product of every stored normal. Flat axis-aligned surfaces are exact.
- Environment photons are emitted from a beam square over the frame bounds and are not stored at
  their first (direct) hit, matching the existing rule that direct next-event estimation owns the
  first diffuse hit; emitting-face photons ignore the near-fade (which is a receiver-distance
  control, not an emission distribution) when gathering indirect light.
- A window control remains out of scope; the Render place keeps the photon map off. The primary
  checkout adds this ADR's row in `docs/decisions/README.md`, the `plan/map.md` anchor update and the
  changelog line after the stream merge.
