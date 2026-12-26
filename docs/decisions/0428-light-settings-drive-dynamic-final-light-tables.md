# 0428. Light settings drive dynamic final-render light tables, and the viewport keeps its caps

- Status: Accepted
- Date: 2026-12-26

## Context

ADR 0424 taught the model, commands, card and MCP every Blender-like light setting but the final
tracer still ignored them, and the frame carried only the first sun, eight points and four
rectangles through the uniform. Y97/Y98 implemented Spot and finite-size sampling; Y99 had to make
every remaining setting affect the CPU and GPU final renders and remove the caps that kept a
scene with several suns, rectangles or spots from rendering all its lights.

## Decision

- **The scene frame carries every authored light.** `scene::Lighting` gains one parallel settings
  vector per point and rectangle (`point_settings`, `area_settings`), key-lobe settings and the
  additional authored suns (`suns`). The existing point/area/key geometry fields remain unchanged,
  so the viewport keeps taking its first eight points, four rectangles and one sun with no code
  change; those viewport limits stay recorded as debt.
- **The final renderer uses dynamic tables in its existing scene-data storage buffer.** Point
  entries (32 words), rectangular entries (32 words), extra-sun entries (16 words) and their
  alias tables are appended to the light-revision `scene_data` buffer, located by offsets in the
  uniform, so no new storage binding is needed and no fixed light count remains. The uniform
  reserves 32 light-mix channels (`MIX_CHANNELS = 33` with the world channel) and carries each
  compacted light's channel; extra suns have their own table and channel rows. The old fixed
  point/area arrays and portal tables leave the uniform.
- **Neutral values preserve the legacy picture.** An exposure of zero, factors of one, cast-shadow
  on, spread 180°, rectangle faces, normalize off, angle/radius zero and a single sun keep the
  same arithmetic and bits as before; the T0 fixture names those neutral values explicitly.
- **Temperature becomes one linear colour in the scene builder** through `materials::kelvin_rgb`
  (the library's Planckian-locus fit), replacing the authored RGB colour. Exposure is a stop
  multiplier applied at the same boundary (into power, radiance and key/sun irradiance).
- **Area shapes are uniform-area domains:** Rectangle/Square use the two half-edges, Disk/Ellipse
  sample the concentric map over the two half-axes and use `π·w·h` as their area; Square and Disk
  use their width on both axes. Spread restricts emission to a cone of `spread/2` about the face
  normal while the sampling density stays uniform over the whole face. `normalize = true` keeps
  the face's radiance fixed at a 1 m² reference (`P/(π·1 m²)`) so resizing does not change its
  brightness; `false` keeps the authored watts as total emitted power (the legacy picture).
- **Per-lobe factors split the surface response.** `bsdf::eval_factored` (and the WGSL mirror)
  returns `diffuse·diffuse_factor + specular·specular_factor`, keeping a direct `eval` call when
  both are one; `diffuse` is Lambertian/subsurface and `specular` is metal/dielectric/GXX, sheen
  and coat. `volume_factor` scales a light's existing volume in-scatter, and `cast_shadow = false`
  skips shadow rays for surface and volume lighting.
- **Multiple suns join the unified selector** as `SOURCE_SUN`; finite extra suns get the same
  BSDF-hit MIS complement as the key sun, and all suns/points/rectangles contribute volume
  in-scatter when enabled. Photon emission still starts from the key sun's plane; extra suns,
  area volume scattering and the viewport caps are recorded as follow-up debt rather than guessed.

## Consequences

- A scene with two suns, five or more rectangles and ten or more spots renders every light in the
  final CPU and GPU tracers, and light-mix channels extend to 32 live named lights.
- The final uniform layout and the GPU light accessor functions changed together; the shader's
  parse/validation tests and the layout packing tests pin the strides and offsets.
- The viewport still caps lights and ignores the new per-lobe factors; that is a recorded debt, not
  a second final-render behaviour.

## Related

- [0424](0424-a-light-carries-blender-like-settings-in-model-units.md) — the model fields.
- [0247](0247-a-rectangular-light-is-a-face-at-watts.md) — a rectangle is a face at watts.
- [0399](0399-a-light-is-selected-by-power.md) — light selection weights.
