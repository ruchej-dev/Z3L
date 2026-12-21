# Camera, lens and framing

A furniture picture reads as a photograph when the eye height feels like a person's, the lens keeps
verticals calm, and the frame leaves a little air around the furniture.

## Commands and units

- `camera.create` — `parent`, `name`, `placement`, `projection`, optional `look_at` (world point in
  **micrometres**). The placement `translation` is the eye in **millimetres** float; `rotation` is
  a unit quaternion `[x, y, z, w]`.
- `camera.aim.set` — `camera` and world `target` in **micrometres**.
- `camera.projection.set` — `projection`: `{"kind": "perspective", "fov_y": <millidegrees>}` or
  `{"kind": "orthographic", "height": <micrometres>}`. `fov_y` accepts 1°–179°, written in
  millidegrees (`44000` = 44°).
- `camera.lens.set` — `lens`: `{"aperture": <µm>, "focus": <µm>, "sensor_height": <µm>}`.
  Aperture is the radius (`0` is a pinhole that renders everything sharp, `8000` an 8 mm radius);
  focus is the eye-to-plane distance (1 mm to 1 km); sensor height is the vertical film height
  (1–1000 mm, born 24 mm full frame). The camera card shows focal length, f-stop, sensor height
  and focus; focal length and f-stop derive from `fov_y`, `aperture` and `sensor_height`
  (`a = f / (2 N)`), so a headless recipe sets the stored fields, not an f-stop.
- `camera.size.set` — `size`: `{"width": <px>, "height": <px>}`, sides 16–8192 px and at most
  16 megapixels.
- `scene.active_camera.set` — `camera` id; without it `z3l render --camera scene` uses the
  built-in camera, not your authored one.

## The aiming convention

A camera looks along its **local `-Z`** and keeps local `+Y` as close to world `+Z` as the aim
allows. `camera.aim.set` or `camera.create` with `look_at` does the rotation for you; using
`node.placement.set` with a hand-written quaternion is the exception, not the default.

World axes: `+Y` is the piece's front, `+Z` is up, and `+X` is the viewer's left when standing in
front (see `z3l guide`).

## Choosing the frame

- **Eye height**: for a kitchen or furniture piece seen by a standing person, roughly 1.5–1.7 m.
  The measured kitchen eye was `[2100, 4600, 1600]` mm or `[2150, 4650, 1520]` mm (mm, not µm).
- **Distance and field of view**: a 44° vertical field (`fov_y: 44000`) at about 3.7 m focus gave
  a natural interior perspective; a wider lens (larger `fov_y`) exaggerates the room, a narrower
  one flattens it like a catalogue plate. Full-frame 35 mm lens is ≈ 40° vertical; 50 mm is ≈ 27°.
- **Aim point**: aim at the visual centre of the composition, not the floor. The kitchen aimed at
  `[1300000, 950000, 1080000]` µm (1.3 m, 0.95 m, 1.08 m) with the eye at 1.6 m.
- **Cutaway**: place the eye on the open side of the room; a camera outside a full wall sees only
  its back, and a camera-side wall is omitted rather than hidden (visibility is editor state and is
  not saved in the scene).
- **Ceiling**: keep the eye below the ceiling so the frame includes the walls and room top without
  clipping through them.
- **Furniture edges**: leave a little margin around the piece; check with `--camera scene`, not
  just `--camera fit` (`fit` frames the whole document including lights and helpers).

## Still versus headless

`--camera scene` renders the document's active authored camera (the one
`scene.active_camera.set` names). `--camera fit` is the diagnostic framing of the whole document.
If the scene has no active authored camera, `--camera scene` falls back to the built-in view — aim
and activate a camera before calling a render final.

The viewport shows the same camera when the active camera is set (U184 lets one view look through
another camera temporarily); the saved document stores only `active_camera`, never a per-window
camera.

## Checklist

- [ ] Eye translation is in millimetres, target in micrometres.
- [ ] `look_at`/`camera.aim.set` used rather than a guessed rotation.
- [ ] `scene.active_camera.set` points at this camera.
- [ ] `fov_y` in millidegrees, lens `aperture`/`focus`/`sensor_height` in micrometres.
- [ ] The eye is on the cutaway side, below the ceiling, and the piece is fully in frame.
- [ ] Aperture is 0 for a sharp catalogue check, or small enough that focus falloff is intentional.
