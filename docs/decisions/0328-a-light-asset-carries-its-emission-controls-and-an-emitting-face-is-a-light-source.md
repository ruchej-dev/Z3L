# 0328. A Light asset carries its emission controls and an emitting face is a light source

- Status: Accepted; implements ADR 0319's Light type and controls for Y18
- Date: 2026-12-18

## Context

ADR 0319 made the material asset's type immutable and named the Light controls — colour or
temperature, intensity, emission mask, directionality, near fade and two-sided emission — but the
library still stored emission as two channels of a base, and the tracer treated an emissive face as
a surface that emits only when a scattered ray happened to land on it. The values a workshop types
had no unit or range to be refused against, and a lamp close to a board had no control that removed
its hot spot.

## Decision

- **A Light record owns its emission controls in a `light` block and carries no base or coat.**
  `materials::Light` holds a `LightColour` (a linear RGB `0..=1` colour **or** a blackbody
  temperature in `1700..=25000` K — one at a time), an intensity `0..=1000`, an optional mask
  picture path (the same relative-path rule a decor and a normal map follow), a directionality
  `0..=1`, a near fade `[start, end]` in `0..=10 m` with `start <= end`, and a two-sided switch.
  Every value is validated where it is built and a refusal names the field and its range.
  `MaterialKind::Light` requires the block and refuses a base or coat; a Surface refuses a block.
- **The material library schema is 9.** A Light record writes only `light`; the base's emission
  channels stay for Surface records. An explicit upgrade of a schema-8 or older library converts a
  Light record's stored `emission`/`emission_strength` into the new block and keeps the old file
  byte for byte as `library.json.v<old>.bak` (ADR 0306); a newer file or an unknown schema is
  refused and written nowhere.
- **A temperature becomes linear RGB once, in the library.** `materials::kelvin_rgb` follows Kim et
  al.'s cubic fit of the Planckian locus (CIE 1931 `xy`, valid 1667–25000 K), takes it to XYZ with
  `Y = 1`, converts with the standard linear sRGB matrix and scales the brightest channel to one:
  6500 K is a near white, 2700 K a warm lamp, 10000 K a blue sky.
- **The directionality narrows the beam and keeps its power.** The emitted radiance toward a
  direction at `cos` from the face normal is `((n + 2) / 2)·cos^n` with `n = 4·spread/(1 − spread)`
  capped at 4000; `spread = 0` is an even diffuser (radiance independent of angle). The total
  emitted power is the same for every spread.
- **The near fade is a local attenuation, never a change to inverse-square.** At a distance at or
  below `start` the emitter casts nothing onto the receiver, past `end` the illumination is
  untouched, and between them a smoothstep ramps. It is read wherever a receiver is known (the
  light sample and a scattered ray's hit) and never on what the camera sees of the emitter itself.
- **The mask is the surface's own decor coordinate.** White emits, black hides and the linear
  colour multiplies the emission. A face faced with a decor reads the mask at that decor's
  coordinate; a bare light panel reads a planar projection of its own frame in one-metre tiles.
- **The tracer samples emitting faces as light sources.** The host builds an alias table over the
  faces with positive emitted power (weight `luminance · strength · area`) and uploads it beside
  the faces; the shader draws one face by power, a uniform point on its triangle, evaluates the
  emission (lobe, mask, near fade, two-sided) toward the vertex and balances the estimate against
  the BSDF's own density with the same power heuristic the rectangular lights use. A scattered ray
  that lands on an emitter is weighted with the same balance, so the two strategies share one path
  instead of counting it twice. A single-sided face emits from the side its winding normal faces,
  so a closed sphere with outward normals emits in every direction.
- **`scene::Surface` carries the controls; the preview and the render share one mapping.**
  `emission_spread`, `emission_near_fade` (mm) and `emission_two_sided` ride on the surface,
  `scene::EmissionMask` travels on the drawable like a normal map, and `scene_build::paint_of_light`
  is the one function that turns a Light record into a paint: a black surface — it emits and does
  not shade — with those fields. A Light record's mask picture resolves through the catalog's
  `mask_picture`, from the library the record came from.

## Consequences

- `GpuFace` grows from 256 to 288 bytes: two `vec4`s carry the emission controls and the mask and
  emitter slots. The emitter table is a seventh read-only storage buffer, which is the eighth and
  last storage binding the default shader-stage limit allows.
- A workshop `library.json` of schema 8 or older upgrades explicitly from the window or
  `z3l materials --upgrade`, keeping the old file; a schema-9 file does not open in an older build.
- The Light inspector with all six controls is U201; the assistant's material surface is J34 and
  reads the same records.

## Related

- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  the immutable type and the listed Light controls.
- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — explicit upgrades and backups.
- [0247](0247-a-light-can-be-a-window.md) — rectangular lights and the MIS balance the emitter
  sampling reuses.
- [0327](0327-a-material-decor-stores-one-continuous-grain-angle.md) — schema 8, the previous bump.
