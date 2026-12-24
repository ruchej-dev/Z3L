# 0412. Dust light shafts replace the global fog veil

- Status: Accepted; supersedes [0408](0408-volumetric-light-is-a-render-setting-single-scattering-global-fog.md)
- Date: 2026-12-24

## Context

The owner reviewed Y72/Y75's homogeneous fog and reported that it looks like darkened glass in
front of the camera. Real room air is invisible: a beam is visible only where strong direct light
scatters off dust inside it, so the shaft is non-uniform, has density bands and soft penumbra
edges, and fades into the depth of the room without darkening the rest of the picture. The
volume remains a render setting (no document data, no schema bump) and still uses only the sun/key,
sky sun and point lamps with the existing glass-aware shadow traversal.

## Decision

- **No veil.** The camera ray is no longer multiplied by a homogeneous transmittance and no
  uniform glow is added. The medium only adds single-scattered direct light that reached the point
  through the existing `visibility` traversal; air outside a shaft leaves the surface radiance
  identical to the volume-off picture. OFF and zero density stay byte-identical.
- **Inhomogeneous dust.** A deterministic static world-space 3D value-noise fBm (three octaves,
  existing shader `value_noise`, no new storage binding) modulates the extinction per step:
  `density_factor = (1 - band_depth) + band_depth * 2 * smoothstep(0.25, 0.75, fbm)`, with the Z
  axis stretched for horizontal striations; `band_depth = 0` is uniform and `1` leaves empty gaps.
  A smooth envelope `exp(-distance/falloff) * exp(-max(z, 0) / (0.5 * falloff))` fades the dust
  with distance from the camera/aperture and height above the floor.
- **Soft edges.** Each shadow ray is averaged over four deterministic directions on a small cone
  (`VOLUME_PENUMBRA = 0.04` radians around the sun/sky sun or lamp direction), turning a shaft
  border into a smooth gradient while each tap keeps Fresnel/Beer–Lambert glass attenuation and
  opaque blocking.
- **Model and controls.** `final::volume::Volume` keeps its render-setting contract and validation
  by field name, adds `noise_scale` (0.05..5 m, default 1.5 m), `band_depth` (0..1, default 0.75)
  and `falloff` (0.5..50 m, default 6 m), and the on-state defaults become density 0.08 1/m,
  brightness 1.6, anisotropy 0.5 so a sunlit interior shows visible shafts without slider
  tweaks. A third uniform `vec4` `volume_shape` carries the shaping values (no new binding).
  Render Setup's Light-card Volume section exposes on/off, density, colour, brightness, falloff,
  and Advanced noise scale, band depth and anisotropy in EN/RU; default OFF; a volume edit still
  marks kept pictures Out of date through `RenderInputs`. Spectral + volume stays refused.
- **Verification.** CPU tests cover validation by name, noise determinism/range/banding, envelope
  monotonicity, phase normalization, units and off/zero identity. Opt-in GPU tests cover no-veil
  background equality, glass attenuation/opaque blocking, point-lamp localization, spatial density
  variation, a gradient across a shadow border, distance falloff, OFF byte identity and the
  sunlit-room evidence PNGs in `target/volume-shafts-{off,on}.png`. The Y72 cost budget stays
  +20 % preview / +25 % final over OFF, or a measured justified budget is recorded in
  `docs/performance.md` §1.20.

## Consequences

- A maker turns on dust shafts in a sunlit room and sees bands and soft beams without the room
  being dimmed by a fog veil.
- A separate penumbra control is deliberately not added: the fixed small angular spread is part of
  the shaft model, and the shaping controls are the ones actually used.
- Area emitters, emitting faces, sky dome/environment scattering, bounded volume boxes, multiple
  scattering, volume denoise, spectral/wavelength extinction and saving volume state in the scene
  remain extension points and debt.

## Related

- [0408](0408-volumetric-light-is-a-render-setting-single-scattering-global-fog.md) — superseded:
  the homogeneous global fog was replaced by dust shafts.
