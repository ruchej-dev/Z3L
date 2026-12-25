# 0422 — One importance-selected light source per vertex with its probability in every MIS density

Date: 2026-12-25
Status: Accepted; amends 0345 and 0377 (all light strategies share one selection probability)

## Context

Before Y90, `direct_light` at the primary vertex traced the key sun, a point light, a rectangular
light, an emitting face and the environment one after another, so a vertex paid two or more shadow
rays and every source received a sample on every sample index. Y78's stochastic secondary NEE
covered only the reservoir path and used class-level power weights without putting the class
probability into the area/emitter MIS densities. Cycles and the measured reference use a light tree
or equivalent importance choice: one source per vertex, with the probability it was chosen carried
through the estimate and through the density that competes with BSDF sampling.

## Decision

- **One unified importance draw per vertex picks exactly one source leaf.** The leaves are the
  active key sun, the compacted point lights, the compacted rectangular lights, the emitting-face
  bundle and the active environment map or physical sky (uniform environment keeps its BSDF-only
  path). A leaf's local weight is an irradiance-like estimate: point power over distance squared
  times receiver cosine, rectangle radiance times area times receiver and emitter cosines over
  distance squared (receiver cosine floored at 0.05 so a large face whose centre is behind the
  normal never loses support), emitting-face bundle energy over `PI` times its bounding-sphere
  falloff, key irradiance times cosine, and the map's mean luminance over the sphere times its
  intensity and `PI` (or the sky's dome plus sun terms). The source count is bounded (at most 8
  points, 4 rectangles, key, emitter bundle and environment), so the shader scans the leaf list in
  one cumulative draw rather than carrying a pointer tree in the exhausted scene-data buffer; the
  emitter bundle keeps the existing power alias table as its conditional second draw.
- **The returned selection probability is the source's density.** It multiplies the area, portal,
  emitter, environment-map and sky-dome densities and divides their delta (key, point, sky-sun)
  terms. The BSDF-hit branches recover the same probability at the scattering vertex (including
  the reduced distribution when the reservoir owns point/area at that vertex), so every
  two-strategy balance and the portal three-strategy power heuristic still sums to one pointwise.
  A ray's previous position and normal are carried beside `last_normal` for that recovery.
- **Light mix tags the selected source's channel.** `DirectLight` carries the kind/index-derived
  channel so the mix path adds one contribution to the point's, rectangle's, key's or world channel
  without sampling a second source; the reservoir still owns point/area at its two vertex depths
  and keeps its own source-density/MIS contract.
- **No new binding, no new buffer, no schema or metadata change.** The uniform gains two `vec4`
  words: the emitting bundle's bounding sphere and the scalar emitter/map energies. The CPU layout
  computes the bundle from the same logical emitters the alias table expands, in world space for
  instanced templates.

## Consequences

- A vertex without a reservoir traces one NEE shadow ray instead of one per class (two for a portal
  rectangle or a sky source, which are two strategies of one selected source), and importance
  spends the sample on nearby/stronger sources instead of the fixed power-only class order.
- Tests in `light.rs` check the importance distribution and that dividing a contribution by its
  selection probability is unbiased; GPU tests cover the analytic two-window plate, sun+area
  shadows, portal room, emitting/key/sky/HDRI fixtures, light mix, the four stored reference-bench
  limits and a new multi-lamp/window/emitter/key fixture.
- On the eight-lamp/four-half-hidden-window reservoir fixture at 48×36, 32 spp, Y90's off path
  lowers the relative picture error from 0.08013 to 0.03403 and wall time from 1.659 s to 1.556 s
  (one source instead of point+area per vertex); the opt-in reservoir's own error stays 0.127 with
  its mean within 4 % of the reference, so its test now guards its measured noise floor instead of
  demanding it beat the cleaner tree path. The 32×24@64 spp interior benchmark probe trace drops
  from 22.2 ms (Y89) to 17.3 ms with the same RMSE 0.295974; stored bench RMSE on the current code
  is interior 0.295974, glossy 0.011741, caustic 0.009573, wood 0.001829, all inside their limits.
  The new mixed fixture at 40×30, 64 spp has relative error 0.01660 in 13.2 ms trace and mean
  0.07431 against 0.07421 at 512 spp.
