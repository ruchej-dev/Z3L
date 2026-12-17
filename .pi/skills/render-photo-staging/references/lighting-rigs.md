# Lighting rigs

A furniture photograph is built from a key, a fill and a few practicals, not from one bright light.
Stage the rig in one recipe so it is a single undo entry and a single revision.

## The aiming convention

A camera looks and a sun or a rectangular light emits along its **local `-Z`**; a point light
radiates from its origin. `camera.create` and `light.create` take an optional `look_at` world point
in **micrometres**, and `light.aim.set` / `camera.aim.set` re-aim an existing node at a world
`target` in micrometres. An aim takes local `-Z` onto the direction from the eye to the target and
keeps local `+Y` as close to world `+Z` as possible. A target at the eye is refused.

`node.placement.set` takes a `placement` object: `translation` in **millimetres** float, `rotation`
a unit quaternion `[x, y, z, w]`. Do not put micrometres in a placement.

## The room preset

`light.rig.create` with `{"parent": <id>, "preset": "room", "centre": [x, y, z]}` (centre in
micrometres, default origin) stages five named lights in one call:

- `Key sun` — sun, intensity 2.5, colour `[1.0, 0.96, 0.90]`;
- `Window` — area, 40 W, `1200 × 1400` mm, colour `[0.90, 0.95, 1.0]`;
- `Fill` — area, 20 W, `1000 × 1000` mm, colour `[1.0, 0.98, 0.95]`;
- `Ceiling` — point, 60 W, colour `[1.0, 0.82, 0.64]`;
- `Pendant` — point, 40 W, colour `[1.0, 0.78, 0.56]`.

The preset is a starting point; the powers are small for a room measured in metres and the kitchen
staging raised the window and fill by orders of magnitude. Read the scene box first and scale.

## A measured kitchen rig

The `kitchen-photo` staging used these values (`light.params.set`, `light.aim.set`,
`node.placement.set`):

- `Key sun`: intensity `2.8`, colour `[1, 0.94, 0.84]`, aimed at `[1200000, 900000, 700000]` µm.
- Window: area, colour `[0.95, 0.97, 1.0]`, intensity `3800` W, size `1000000 × 1300000` µm,
  aimed at `[1600000, 2300000, 1100000]` µm.
- Fill: area, colour `[1, 0.97, 0.92]`, intensity `1000` W, size `1600000 × 1300000` µm,
  aimed at `[1400000, 800000, 1100000]` µm.
- Ceiling point: colour `[1, 0.88, 0.72]`, intensity `160` W.
- Pendant point: colour `[1, 0.82, 0.62]`, intensity `80` W.
- Under-cabinet strip: area, colour `[1, 0.88, 0.72]`, intensity `110` W,
  size `1700000 × 40000` µm (a long strip, 40 mm tall).
- A later lower-camera variant raised the strip to `220` W, pendant to `150` W, ceiling to `170` W
  and aimed the camera lower.

## What each light does

- **Sun / key** sets the main shadow direction and the overall mood; a slightly warm colour
  (`[1, 0.94, 0.84]`) keeps white boards from looking cold.
- **Window area** is the soft daylight source at the opening; its face size matters more than its
  intensity for the softness of the penumbra. Aim it into the room, not at the wall.
- **Fill area** from the open (cutaway) side lifts shadow detail without flattening the key; keep it
  distinctly weaker than the window so the ratio stays visible.
- **Practicals** (ceiling, pendant, under-cabinet strip) are warm and moderate. They give the
  interior life but should not become the key; a strip light is a wide, thin rectangle aimed down.
- A point light radiates from its origin and has no aim; moving it is `node.placement.set`.

## Checklist

- [ ] No light is inside a wall or behind the visible face.
- [ ] The window area aims into the room through the opening, not away from it.
- [ ] The strip is a thin rectangle (`height` around 40 mm), not a square.
- [ ] No two surfaces share a plane; check coplanar faces before blaming the light (see
      `visual-render-check`).
- [ ] Light powers and studio percentage are balanced together; changing one usually needs the
      other, see `references/exposure-studio.md`.
