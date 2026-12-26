# 0424. A light carries Blender-like settings in model units, with Spot as a fourth kind

- Status: Accepted
- Date: 2026-12-26

## Context

A light node held only a kind, a colour, an intensity, a face size and an optional IES profile
(ADR 0036, ADR 0247). The final render's next tasks need the settings a maker expects from a
Blender-style lamp: a sun's angular diameter and W/m² strength, a lamp's emitting radius, a spot
cone with a blend, an area face shape and spread, a blackbody temperature, an exposure trim,
shadow casting, per-lobe factors and a portal flag. Y96 adds the model, commands, card and MCP
schema only; the tracer keeps ignoring the new fields so the frozen T0 baseline stays bit-identical.

## Decision

- **`LightKind::Spot`** is a fourth kind. Every kind carries one flat wire layout of settings, as
  the face size already is, so switching a light's kind never loses an edit.
- **Units and ranges are the document's own.** Angles are `units::Degrees` (`angle` 0..=180,
  `spot_size` 1..=180, `spread` 0..=180), lengths are `units::Length` (`radius` 0..=10 000 mm),
  temperature is kelvin 1700..=25000, exposure is -10..=10 stops, and the diffuse, specular and
  volume factors are 0..=1. A value outside a range is refused on build, edit and load with a
  sentence naming the field.
- **Sun strength moves from a multiplier to W/m².** The old frame multiplied a sun's colour by its
  intensity directly, which is irradiance in watts per square metre; one old unit is therefore one
  W/m² and every fixture keeps its numeric value and its frozen picture. The case's face is 5 000 W
  in the model; the renderer keeps reading the field unchanged until Y97..Y99 teach it the new
  settings.
- **Neutral model defaults and creation defaults are different where the task says so.** A loaded
  or programmatically constructed spec defaults to a delta sun (`angle = 0`), a delta lamp
  (`radius = 0`), `Rectangle` area face, 180° spread, 6500 K unused temperature, exposure 0, shadows
  on, factors 1, normalize and portal off, 45° spot size and 0.15 blend: these reproduce today's
  look. `light.create` fills an absent sun angle with 0.526° and an absent point or spot radius with
  250 mm, the creation defaults a maker expects; fixtures that freeze today's look name the neutral
  zeros explicitly so later soft-shadow tasks keep a byte-identical legacy path.
- **The renderer ignores the new fields in this task.** `app/src/scene_build.rs` reads a Spot as a
  point lamp until T2 gives it a cone; the frozen T0 light-parity reference and gate are unchanged
  and the legacy byte-identity tests stay green.
- **The card edits them in three sections:** *Light* (kind including Spot, colour or temperature,
  strength/power, exposure, shadows, factors), *Emission* (the kind's own shape: sun angle, lamp
  radius, spot cone and blend, area shape, sides, spread, normalize, portal), *Aim* and
  *Photometry* as before. One edit is one undo entry.
- **Schema 64** replaces the old layout per ADR 0096: the golden scene, recipe scenes, part
  documents and light-parity fixture are regenerated; there is no old loader.
- **Deferred as debt:** per-lobe ray-visibility flags (diffuse/specular/transmission visibility)
  beyond the factors and `cast_shadow`, light linking, and the renderer implementations of the
  settings (Y97..Y99).

## Consequences

- A light wire grows sixteen fields, all backward-compatible with a command that omits them because
  the command defaults fill them; MCP's `command_list` schema derives from the same parameter
  structs and publishes Spot and the new fields without a second definition.
- `light.params.set` replaces the whole spec, so a client that sends only the old four fields
  resets the new ones to their neutral model defaults.
- Blender's settings were studied for behaviour only (public Blender documentation and the task's
  own directive); no code, text or data was copied.

## Related

- [0036](0036-cameras-and-lights-are-scene-objects.md) — lights are scene objects.
- [0039](0039-point-lights-use-watts-and-inverse-square-falloff.md) — watts and falloff.
- [0247](0247-a-rectangular-light-is-a-face-at-watts.md) — the area emitter.
- [0096](0096-before-the-first-release-the-format-has-no-past.md) — the schema bump.
