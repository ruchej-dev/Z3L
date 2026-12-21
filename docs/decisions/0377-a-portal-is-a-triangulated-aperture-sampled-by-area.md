# 0377 — A portal is a triangulated aperture sampled by area, with the inscribed rectangle as fallback

Date: 2026-12-21
Status: Accepted

## Context

[0345](0345-a-portal-is-an-aperture-that-samples-a-window-light.md) made a portal the largest strictly
enclosed axis-aligned rectangle in the occluders in front of a rectangular light (Y24). That is exact
for a rectangular window, but an L-shaped or mullioned opening is only approximated by one rectangle
inside it, and the rest of the aperture remains reachable only through the light's own uniform face
sampling, where the wall rejects most draws. The kitchen measurement of Y24 recorded 0.144 against
0.0265 relative RMSE for the rectangle on a synthetic opening, not zero; the audit asked for the
actual aperture as a mesh once the correctness fixes of Y37 and Y38 landed.

## Decision

- **A portal is an aperture mesh, not one rectangle.** `scene::Portal` keeps its plane rectangle
  `origin ± half_width ± half_height` and may carry up to `MAX_PORTAL_TRIANGLES = 8` world-space
  `PortalTriangle`s (`with_triangles`); a portal with no explicit mesh is the fallback rectangle and
  is packed as its two triangles. `Portal::area_mm2` sums the triangle areas, and `sample_point`,
  `area_pdf`, `contains` and `triangle_count`/`triangle` expose the same area distribution on the
  CPU that the shader reads on the device.
- **`scene_build` triangulates the aperture the wall leaves.** The compressed grid of occluder edges
  is shared by both paths. Free cells reachable from the light-face border are exterior; the remaining
  enclosed cells are decomposed into rectangles by a greedy scan (two rectangles for an L-shaped
  opening, one per pane for a mullion), and each rectangle becomes two triangles. If the decomposition
  needs more than the eight-triangle cap or finds no enclosed cell, triangulation refuses and the
  inscribed rectangle of 0345 is kept. The minimum-share rule (5 % of the light's face) is unchanged.
- **The shader samples the mesh by a cumulative area table and prices it with the real area pdf.**
  `pack_portal` in `gpu/layout.rs` appends ten words per triangle to the shared scene-data buffer
  (three world-space vertices as `f32` bits, then the cumulative area as `f32` bits). The uniform
  carries `portal_table[i] = [first word, triangle count, total area bits, unused]` beside the existing
  `portal_mask`. `portal_point` binary-searches the table with a new portal pick drawn under the
  portal seed and takes a barycentric point inside the chosen triangle; `portal_pdf` intersects the
  portal plane and accepts the hit only when `portal_contains` finds it in a triangle, with density
  `t² / (A |cos θ|)`; `portal_light` uses the same total area and plane normal. The three-strategy
  power heuristic and the compacted light ids of Y24 are unchanged.
- **A portal-less scene stays byte-identical.** A frame with no portal, and a zero-area portal, pack
  no words, leave the portal table zero and keep the mask bit clear, so they take the same draws and
  the same arithmetic as before; the extra portal pick is drawn only when the mask is non-zero.

## Measurements

- `scene_build` unit tests: an L-shaped opening (`[-400,400] × [-300,300]` minus the blocked
  `[0,400] × [0,300]` quadrant) is four triangles with area 360 000 mm²; a vertical mullion splits one
  opening into two panes, four triangles with area 444 000 mm². Both tests integrate the area pdf over
  a 160 × 120 midpoint grid to 1 within 1 %, sample 600 points that stay inside the aperture and out
  of the blocked part, and check the three `light::power_three` weights of one path sum to 1.
- The fallback test leaves five 150 × 600 mm panes behind four bars: ten triangles exceed the cap, so
  the portal is the inscribed rectangle (two triangles, area 90 000 mm²).
- `gpu/layout` unit tests: a rectangle packs two triangles of ten words with the cumulative table
  ending at 200 000 mm²; a two-triangle mesh packs cumulative areas 5 000 and 7 500 mm²; a zero-area
  portal appends no words and leaves the uniform byte for byte unchanged; a non-finite portal is
  refused.
- The synthetic device portal test is unchanged and still reads 32-sample relative RMSE 0.1442 for
  the direct face against 0.0263 for the portal, with the mean brightness kept.
- Owner's kitchen (`kitchen-photo.z3l`, scene camera, 160 × 120, 32 samples against a 512-sample
  reference, the window light isolated from the other lamps and studio as in Y37): the clear opening
  is rectangular, so the mesh is that rectangle and equals the fallback. With 24 bounces the relative
  RMSE is 0.1359 no-portal, 0.1357 rectangle and 0.1357 mesh; with one bounce (direct light only)
  it is 0.1448 no-portal, 0.0882 rectangle and 0.0882 mesh. The whole-scene run at 24 bounces with
  the studio and the other lights reads 0.2820 no-portal against 0.2819 mesh. Reproduce with
  `cargo test -p app --bin z3l the_kitchen_window_portal_mesh -- --ignored --nocapture`.

## Consequences

- A non-rectangular or mullioned aperture is sampled uniformly over its real area; a rectangular one
  keeps the same distribution and cost, and the fallback rectangle is unchanged in the picture.
- The shared data buffer grows by at most 80 words per light with a portal; no new binding, texture or
  pipeline is added. The CPU and GPU read the same triangle table and the same cumulative areas.
- `scene::Portal` carries a fixed inline array, so `AreaLight` stays `Copy`; the frame's viewport path
  pays no heap allocation for a portal.
- The primary checkout folds this record's row, the `plan/map.md` anchor and the `CHANGELOG.md` line
  after the stream merge.

## Related

- [0345](0345-a-portal-is-an-aperture-that-samples-a-window-light.md) — the portal feature and its
  three-strategy MIS.
- [`crates/scene/src/lib.rs`](../../crates/scene/src/lib.rs) — `Portal`, `PortalTriangle`.
- [`app/src/scene_build.rs`](../../app/src/scene_build.rs) — `aperture_grid`, `triangulated_portal`,
  `portal_from_group`, `aperture_of`.
- [`crates/final/src/gpu/layout.rs`](../../crates/final/src/gpu/layout.rs) — `pack_portal`,
  `portal_table`.
- [`crates/final/src/gpu/shader.wgsl`](../../crates/final/src/gpu/shader.wgsl) — `portal_point`,
  `portal_pdf`, `portal_light`.
