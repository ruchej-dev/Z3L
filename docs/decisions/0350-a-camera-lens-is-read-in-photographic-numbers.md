# 0350. A camera lens is read in photographic numbers

- Status: Accepted; extends [0249](0249-a-cameras-lens-is-document-data.md)
- Date: 2026-12-19

## Context

ADR 0249 put the lens on the camera as two lengths: an aperture radius and a focus distance, with
the thin lens, the circle of confusion and the camera card already in the tree (Y5). The owner asked
for Maxwell-level camera controls and chose to keep that storage: a maker thinks in focal length
(mm), f-stop, film height and focus distance, not in an aperture radius in millimetres.

Focal length and f-stop are not free numbers under the current storage: a vertical field of view
`fov_y` on a film `sensor_height` high fixes the focal length `f = (sensor / 2) / tan(fov / 2)`,
and the stored aperture radius `a` fixes the f-stop `N = f / (2 a)`. Without a film height neither
number can be derived, and a fixed 24 mm constant would be a magic number hidden in the card.

## Decision

- **`CameraLens` gains `sensor_height: Length`**, validated to 1 mm..=1 m and born at 24 mm
  (full frame, 36 by 24). `CameraLens::new` keeps its two arguments and uses the default height;
  `CameraLens::with_sensor_height` checks all three values. The scene schema moves to 55 and the
  one golden file is regenerated (ADR 0096). The renderer and `scene::Camera` ignore the film
  height: the picture still comes from the aperture radius and the field of view.

- **The camera card reads and writes photographic numbers.** The perspective projection row is
  focal length in millimetres; typing one writes `fov_y`; the lens section holds f-stop (0 is the
  pinhole), sensor height and focus distance. Typing an f-stop writes the aperture radius
  `a = f / (2 N)`; changing the sensor height rescales the focal length of the same field of view;
  changing the focal length keeps the stored aperture radius, so the f-stop readout follows it.
  The same lens rows stand in both projections, with f-stop disabled and a sentence in an
  orthographic view, which has no lens to focus.

- **One fact, one field.** Vertical field of view is no longer drawn beside focal length: the
  perspective row is the focal length and the stored `fov_y` is its source of truth behind the
  card. `camera.lens.set` and `camera.projection.set` stay the only commands; the card converts at
  the command edge.

## Consequences

- A saved scene still renders the same picture its lens and field of view produced; the new sheet
  of photographic numbers is a derived view, and a hand-edited file still speaks the stored
  lengths in micrometres.
- An old scene file (schema 53) stops opening, as every schema bump does before 1.0 (ADR 0096).
- A headless recipe sets `aperture`, `focus` and `sensor_height` in micrometres; the camera card is
  the one place that converts to and from f-stop and focal length.

## Related

- [0249](0249-a-cameras-lens-is-document-data.md) — the lens on the camera, kept whole.
- [0248](0248-a-lens-is-the-renders-setting-and-a-sample-is-a-point-of-the-aperture.md) — the thin
  lens and the circle of confusion.
- [0096](0096-the-data-format-has-no-past.md) — the schema bump.
