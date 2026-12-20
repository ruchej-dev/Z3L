# 0368 — A finish gains subsurface scattering, anisotropic GGX and glass dispersion

Date: 2026-12-20
Status: Accepted; adds the channels [0243](0243-a-surface-is-a-base-and-one-coat.md) deferred

## Context

[0243](0243-a-surface-is-a-base-and-one-coat.md) fixed the surface model as a base and at most one clear
coat, with diffuse, GGX metal, dielectric specular/sheen and a refractive pane. It left three finish
channels out on purpose: subsurface scattering, anisotropy and dispersion. Upholstery, plastics and
organic skins need bounded subsurface transport; a brushed or turned metal and a lacquered coat need
an anisotropic highlight; and thick glass needs a per-channel index of refraction. The tracer tracks
linear RGB throughput on one direction per path, and its library is a plain JSON file that upgrades
explicitly, so the decision must say what each channel is, how the path carries it and what defaults
cost.

## Decision

- **Channels and ranges.** A base gains `subsurface` (`0..=1`, default 0), `subsurface_radius` (a
  `Length` in `0..=100 mm`, default 1 mm), `anisotropy` (`0..=1`, default 0) and `dispersion`
  (`0..=0.5`, default 0). A coat gains `anisotropy` (`0..=1`, default 0). Every value is validated
  when the record is built: a bad scalar is `MaterialError::Field` naming `base subsurface`,
  `base anisotropy`, `base dispersion` or `coat anisotropy`; a bad radius is
  `MaterialError::LengthField` naming `base subsurface radius` in micrometres. The library wire is
  schema 13; the new fields default and are omitted when neutral, and schemas 2..=12 upgrade through
  the existing backup path.
- **Subsurface is bounded two-stream diffusion.** In the non-metal base a share `subsurface` of the
  old diffuse lobe is replaced by a cosine lobe whose per-channel albedo is the Kubelka–Munk
  two-stream reflectance, evaluated stably as `R = 1 / (1 + k + sqrt(k² + 2k))` with
  `k = (1 - a) / a` and `a = albedo · exp(-absorption · radius)`. It is exact at both ends: `a = 0`
  returns 0 and `a = 1` returns 1, so a white non-absorbing base is the white furnace at every
  radius and angle, while darker albedo or absorption over a longer radius returns less and never
  more than incoming energy. The remaining `1 - subsurface` is the diffuse lobe it always was, and
  both share the non-metal, after-specular, sheen and coat-transmittance factors. No position is
  transported: the radius is the penetration depth that sets absorption, not a walk through the
  geometry.
- **Anisotropy is GGX along the drawable's grain.** The base metal lobe and the coat lobe use the
  standard anisotropic GGX distribution, directional masking, visible-normal sampling and density
  with `aspect = sqrt(1 - 0.9 · anisotropy)`, `alpha_t = alpha / aspect` along the fibre and
  `alpha_b = alpha · aspect` across it, so the highlight stretches along the fibre. The axis is the
  drawable's grain: its decor direction and fibre axis through the same rotation as `Decor::uv3_with`
  (or the record's quarter turns when no direction is named), else the normal map's direction, else
  its local `+X`; the flattening projects it onto each face's world tangent plane and carries it in
  `soup::Face` / `GpuFace`. The measured energy table gains four anisotropy layers
  (`ENERGY_ANISOTROPY_STEPS = 4`, `ENERGY_LAYER_FLOATS = 272`, 1088 floats at the static tables
  buffer) so Kulla–Conty completion still restores the white furnace for a white metal. `GpuFace`
  grows one `vec4` (`optics`: subsurface, radius, base anisotropy, dispersion) to 336 bytes; the
  world grain axis rides in the spare `w` channels of the three vertices and the coat anisotropy in
  `emboss_uv_b.w`.
- **Dispersion is a per-channel index, sampled per path.** A pane with `dispersion` uses
  `n_R = ior - dispersion`, `n_G = ior`, `n_B = ior + dispersion` (each clamped at 1), in the
  Fresnel/refraction of that channel. A path with no channel yet chooses one of the three uniformly
  inside the sampled reflection or transmission lobe and carries only that channel with a factor
  three; the chosen channel travels with the path through the integrator (`Scatter::channel` and
  the material's channel field), and later pane crossings keep the same channel without another
  factor three. The reported conditional density stays the lobe density, so the light-sample MIS
  balance remains consistent. Smooth and frosted panes both use it, and a parallel slab therefore
  fans a bright edge into red, green and blue edges in index order rather than exchanging channels
  at every crossing.
- **Defaults are bit-identical.** With zero subsurface, anisotropy and dispersion the old lobe
  probabilities, densities, samples and arithmetic are kept branch for branch: the CPU test compares
  every sample, evaluation and density bit for bit against a material with the new fields neutral,
  and the WGSL carries the same zero-channel branches.
- **Interface and library.** The material window adds `Subsurface` and `Subsurface radius` (mm)
  after the sheen rows, `Anisotropy` after metallic, `Dispersion` after absorption (disabled with a
  hint until transmission is above zero, matching absorption), and `Coat anisotropy` in the coat
  card; no new panel, command, shortcut, icon or context-menu entry. The CLI
  `materials set`/`create`/`edit` flags are `--subsurface`, `--subsurface-radius-mm`, `--anisotropy`,
  `--dispersion` and `--coat-anisotropy`, and the MCP `materials` edit carries the same fields
  through `MaterialEdit`.

## Measurement

- **Subsurface** (`bsdf::tests::subsurface_scattering_is_bounded_diffusion_and_a_white_furnace`):
  white white-furnace albedo 1 within 0.5 % by sampling and 1 % by quadrature at cos 0.25, 0.7 and
  1; the coloured/absorbing base matches `subsurface_reflectance` within 0.5 %; larger radius with
  absorption darkens monotonically and never exceeds one. The GPU white sphere returns exactly
  `[1, 1, 1]` and the coloured absorbing sphere reads
  `[0.29080254, 0.13734137, 0.06045902]` against the CPU diffusion `[0.29080257, 0.13734135,
  0.06045903]`.
- **Anisotropy** (`bsdf::tests::an_anisotropic_metal_keeps_its_energy_and_stretches_the_highlight_along_the_fibre`):
  white anisotropic metal returns within 3 % of one at cos 0.3 and 0.8, sampling and quadrature
  agree within 2 %, the lobe at normal viewing is over 5 % brighter along the fibre at a 0.22 rad
  offset, and the coat's anisotropic lobe matches its quadrature. On the GPU plate highlight
  (64 × 64, 64 samples, roughness 0.6, anisotropy 0.9) the second moments are round 280.8 / 280.8,
  along-width 211.5 / 316.9 and along-length 316.9 / 211.5: the stretch follows the decor direction.
- **Dispersion** (`bsdf::tests::dispersion_separates_the_glass_channels_into_an_ordered_spectrum`):
  the transmitted directions use `0.6/1.5`, `0.6/1.6` and `0.6/1.7` for the three channels, each
  sample carries only its channel, and a second crossing on a fixed channel drops the factor three.
  On the GPU slab (ior 1.6, dispersion 0.2, 400 mm, 64 × 48, 128 samples) the half-maximum edge
  columns are red 46 < green 50 < blue 53.

## Consequences

- The energy table grows from 288 to 1088 words and `GpuFace` from 320 to 336 bytes; the CPU BSDF
  energy-table fill now measures four anisotropy layers once at first use.
- Subsurface transport is local and bounded: it does not diffuse across a panel edge or through a
  thin shell, and its radius is physical only through Beer–Lambert absorption. A screen-space or
  volume transport is a later decision, not this channel.
- Dispersion spends one of three samples on each channel at the first pane crossing, so a
  dispersive pane is up to three times noisier per channel than clear glass; the path channel is
  kept thereafter.
- The Render place keeps the default values and adds no control; the material window, CLI and MCP
  material edit are the surfaces. The primary checkout adds this ADR's row in
  `docs/decisions/README.md`, the `plan/map.md` anchors and the changelog line after the stream
  merge.
