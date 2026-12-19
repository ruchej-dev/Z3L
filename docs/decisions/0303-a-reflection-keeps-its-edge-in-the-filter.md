# ADR 0303 — A reflection keeps its edge in the filter, and Print A4 takes 512 samples

Status: Accepted (2026-12-15)

The owner compared the studio still life against the same scene rendered in Blender Cycles and named
the remaining difference: the highlight on the glass and brass balls was crisp and detailed in
Cycles, while in Z3L it looked like a small picture stretched over the ball. The resolution was
correct and the GPU was busy; the filter was the cause. Its three stops — albedo, normal, distance —
know a board from the air and a face from a fold, but a softbox reflected in a smooth sphere has
albedo and normal that vary as slowly as the glass around it. So the filter averaged the reflection
into its surroundings with full strength.

Two changes:

- **The filter stops on the signal as well as on the guides.** For each tap, `filter_at` compares the
  luminance of the neighbourhood's current source pixel with the centre's and multiplies the weight
  by `1 / (1 + (Δ / (σ · max(c, o, floor)))²)` with `σ = SIGMA_RADIANCE = 0.35`. The stop is relative,
  so it behaves the same in a bright and a dark room, and wide enough that ordinary sample noise
  still passes through the filter; across a reflection's edge the difference is order one and the
  tap is nearly shut. A unit test pins a 4 × 4 bright square on a noisy flat field and measures both
  its brightness and its edge.
- **Print A4 asks for 512 samples.** With the retirement threshold decoupled from the blend target
  (ADR 0302), flat surfaces stop early and the extra samples cost about a third more time than 256
  did, not twice: on the still life A4 the run went from about 13 s to 19 s. The halved variance is
  what lets the filter keep a reflection clean rather than smoothing its noise away with its edges.

Consequences: `Frame::filter_at` takes a signal stop beside the three guide stops; `Preset::Print`
becomes 2480 × 3508 at 512 samples and the render-place test follows; the reference comparison with
Blender shows the highlight's shape and edge kept, with tone-mapping and sampling differences
remaining. A draft remains the window's own size at 32 samples.
