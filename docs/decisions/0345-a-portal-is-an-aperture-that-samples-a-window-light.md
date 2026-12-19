# 0345 — A portal is the aperture in front of a rectangular light, and it samples the emitter through it

Date: 2026-12-19
Status: Accepted

## Context

A rectangular light placed behind a wall opening (the owner's `Свет окна` at `x = -140 mm`
behind the left wall's 780 × 1080 mm clear opening) is mostly occluded by the wall around the
opening. The uniform area sampling in `crates/final/src/gpu/shader.wgsl` is unbiased but rejects
most shadow rays, so the few samples that pass carry the whole weight: 32 samples are far noisier
than the same light standing in the opening ([0344](0344-a-render-exposes-bounces-and-a-sample-clamp-and-a-black-pixel-never-converges.md)
recorded the measurement and left the portal as a separate feature).

The tracer needs an aperture to sample through. The document has no portal record, and adding one
would move the scene schema and require a light-card control and a UI audit. The aperture is
already in the scene as geometry: the wall boards and frame bars around the opening.

## Decision

- **A portal is frame data, not document data.** `scene::AreaLight` gains `portal: Option<Portal>`
  (a world-space rectangle with an origin and two half-edges, the same shape and winding convention
  as the light face). A scene with no aperture carries `portal: None`.
- **`scene_build` recognises the aperture automatically.** For each rectangular light it collects
  lit opaque triangles (transmission below 0.5) in front of the face, nearly parallel to it, inside
  2 m; groups them into the nearest depth cluster; projects their light-local bounds onto the light
  face; and finds the largest strictly enclosed empty axis-aligned rectangle on a coordinate grid
  made of the occluders' own edges. The rectangle must stay inside the light's face and cover at
  least 5 % of the light's area. In the kitchen scene it finds exactly the 780 × 1080 mm clear
  opening of light 6910; the fill and strip lights find none.
- **The portal is a third sampling strategy beside the unchanged area sample and the BSDF sample.**
  `Direct light` draws one alias-selected rectangle; when it has a portal, the existing uniform
  area sample is kept and a portal sample is added: a point uniform on the opening (its own Sobol
  pair under a portal seed, drawn only when the frame's `portal_mask` is non-zero), a ray through
  it intersected with the light's plane, rejected when the point lies outside the face or the light
  lies before the opening, and a shadow ray from the shading point. Its density is the portal's
  area-to-solid-angle density times the alias share. The portal sample is drawn and tested before
  the uniform area sample's occlusion rejection, so a blocked rectangle draw never suppresses the
  portal draw or biases the estimator.
- **Three strategies share a path with the power heuristic**
  `p_i² / (p_A² + p_P² + p_B²)`: the area sample's weight includes the portal density, the portal
  sample's weight includes the area density, and a BSDF ray that meets the light weighs against
  both. A light without a portal keeps the two-strategy `balance` expression and takes no extra
  draws, so a portal-less scene is the picture it was byte for byte.
- **The uniform carries the portals after its existing fields:** `portal_origin`,
  `portal_half_width`, `portal_half_height` (four slots each) and `portal_mask` (bit `i` for the
  compacted area light `i`). A non-finite portal is a named `FinalError::Device`; a zero-area one
  is dropped like a degenerate face. `filter_frame` reloads portals after rebuilding lighting for a
  selection.

## Consequences

- The window behind its opening renders with the same mean brightness as before within noise but
  with far less variance; the unoccluded in-opening window and every portal-less scene are
  unchanged.
- `app/src/scene_build.rs` walks the frame's drawables once per area light with a cheap
  bounding-box pass and reads only nearby triangles; the recognition is deterministic and depends
  only on the frame geometry.
- The glass pane is still an occluder for shadow rays ([0247](0247-a-rectangular-light-is-a-face-at-watts.md));
  portal recognition skips transmissive surfaces so the aperture is still found, but the glass
  shadow debt remains its own task.
- A portal is a rectangle, not a polygon: an irregular opening is recognised by its largest
  inscribed rectangle inside the light's face.

## Related

- [0247](0247-a-rectangular-light-is-a-face-at-watts.md) — the rectangular light and its solid-angle
  sampling.
- [0344](0344-a-render-exposes-bounces-and-a-sample-clamp-and-a-black-pixel-never-converges.md) —
  the measurement of the window behind its opening.
- [`crates/scene/src/lib.rs`](../../crates/scene/src/lib.rs) — `Portal` and `AreaLight::portal`.
- [`crates/final/src/gpu/shader.wgsl`](../../crates/final/src/gpu/shader.wgsl) — `portal_light`,
  `portal_pdf` and the three-strategy weight.
