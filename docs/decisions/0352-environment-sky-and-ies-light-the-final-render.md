# 0352. An HDRI environment, a physical sky and IES photometry light the final render

- Status: Accepted; follows [0351](0351-the-renderer-core-and-materials-stay-independent-of-the-application.md)
- Date: 2026-12-19

## Context

The frame carried a uniform environment radiance, a directional key light, point lights in watts and
rectangular emitters; `camera.environment.xyz` was the only light a ray saw when it escaped, and a
lamp's beam was always its own broad profile. Maxwell-level interior daylight needs three more
sources: an image-based environment the author rotates and scales, an analytic sun and sky, and a
luminaire's measured candela distribution. The owner chose **option C** of the Y32 note: the
environment and sky are document data, and an IES profile belongs to the light node it describes.

ADR 0351 keeps the renderer core independent of the application, so the renderer-facing records
live in `scene` and the conversion from the document stays in `app/src/scene_build.rs`.

## Decision

- **The document carries the light.** Schema 56 adds `Project.environment: Environment` with a
  readable tag (`none`, `hdri`, `sky`) omitted when none, and `LightNode.ies: Option<IesProfile>`
  omitted when absent. An HDRI record is a path (1 to 1024 characters, no control characters), a
  rotation inside one turn either way and an intensity `0..=1000`. A sky record is the sun's
  elevation `-10..=90°`, azimuth `0..=360°`, turbidity `1..=20` and intensity `0..=1000`. Every
  out-of-range value is a named refusal from `EnvironmentError`, `IesError` or `ProjectError`, never
  a clamp. Two commands write them: `scene.environment.set` and `light.ies.set`, each one undo entry;
  `light.params.set` keeps its kind, colour, watts and face and never clears a profile.

- **An IES profile is parsed once and stored as data.** `model::IesProfile::parse` reads IESNA LM-63
  files up to 1 MiB with type C (`photometric type 1`) and `TILT=NONE`, capped at 256 vertical and
  256 horizontal angles and 65 536 candela values; a tilt table, another photometric type, more
  rows, an unordered angle or a hostile candela is a readable refusal. The parsed table travels in
  the document, so a saved scene renders the same light without the original file. The lookup is
  bilinear in angle; zero outside the measured vertical span; horizontal tables that reach `360`
  wrap and partial ones clamp to their end columns.

- **The renderer's sky is one documented closed form (Preetham et al. 1999).** `scene::Sky` takes
  the sun's elevation and azimuth, turbidity and intensity and evaluates: the zenith luminance
  `Y_z = (4.0453 T - 4.9710) * tan((4/9 - T/120) * (pi - 2 theta_s)) - 0.2155 T + 2.4192` in
  kcd/m², scaled so one renderer radiance unit is 20 000 cd/m²; a linear zenith tint whose luminance
  is one and that warms with turbidity; a dome shape `(1 + 0.35 theta/(pi/2)) * (1 + 0.6 cos²gamma)
  / 1.6` that rises towards the horizon and the sun and is zero below it; and a warm directional
  sun whose irradiance is `3 * Y_z * intensity * sin(elevation)`. A sun below the horizon fades the
  dome out by ten degrees under it. The shader transcribes the same shape from the uniform's
  zenith radiance, sun direction and sun irradiance, and a device test compares the rendered plate
  against the CPU integral.

- **The HDRI map is a Radiance RGBE decoder in `scene`.** `scene::parse_hdr` reads the standard
  header, `FORMAT=32-bit_rle_rgbe`, a `-Y height +X width` resolution and flat or run-length
  scanlines, converts RGBE to linear RGB and refuses a hostile side (over 16 384), a hostile texel
  count (over 4 194 304) or a channel outside `0..=1e7` by name. `scene::EnvironmentMap` holds the
  decoded picture, a rotation about `+Z` and an intensity, and maps a direction through an
  equirectangular (`atan2`, `acos`) lookup with bilinear filtering. The shell decodes the file once
  per render and hands the map to the tracer through `final::Settings::with_environment_map` and the
  render `Watch`.

- **All new tables ride in the one shared data buffer.** The compute stage's eight storage bindings
  were already spent (`faces`, `nodes`, `sobol`, `energy`, `decor_data`, `photon_grid`, `emitters`,
  pixels). `decor_data` becomes the shared scene table: decor texels and entries first (unchanged
  offsets), then the map's RGB texels (three `f32`-bit words each), the map's Vose alias table over
  `luminance * sin(theta)` (threshold bits, alias column, share bits per texel) and each light's
  IES header and table (four header words, vertical angles, horizontal angles, row-major candela).
  New `Uniform` fields carry the offsets and constants and their WGSL declarations match field for
  field. `layout::scene_tables` appends them and refuses a malformed profile or map by name.

- **Sampling and MIS keep the estimator unbiased.** The environment is sampled by its alias table:
  a texel proportional to `luminance * sin(theta)`, a jittered direction inside it, its solid-angle
  density `share * width * height / (2 pi² sin theta)`, the bilinearly filtered radiance and a
  shadow ray; the BSDF density for the same direction competes through `balance` (one when the
  photon map ends the diffuse path), and an escaped ray is weighted by the same balance between
  its BSDF density and the environment's. The sky dome uses a cosine-weighted hemisphere around the
  shading normal with the matching escape weight; the sky's sun is a delta directional term like
  the key light. An IES profile multiplies a point light's irradiance or a rectangular light's
  radiance by `candela(direction) / mean_candela`, the mean over the sphere for a point light and
  over the downward hemisphere for a rectangle, so the lamp's watts stay its own; the light's local
  frame comes from its world quaternion for a point and from its half-edges for a rectangle.

- **Absent new fields are the old picture.** A frame with no map, no sky and no profile takes the
  same code path as before: the uniform `camera.environment.xyz`, the same point and area weights
  and no environment NEE. A test checks the raw linear value against `albedo * environment` and two
  PNGs with and without the absent map are byte for byte equal.

## Consequences

- `Project::CURRENT_SCHEMA_VERSION` is 56; the golden scene and the recipe scenes and part documents
  are regenerated by their ignored generators (ADR 0096).
- The final render's `Settings` can carry a decoded map, and `Watch` names it for one run; the map
  never enters the document or `scene::Lighting`.
- The light model and its sampling are written once in Rust (`scene`) and once in WGSL
  (`crates/final/src/gpu/shader.wgsl`); device tests compare an HDRI map, the sky and an IES profile
  against analytic integrals.
- A hostile map size, a malformed profile and out-of-range sky or HDRI numbers are named refusals in
  the model, the scene decoder and the renderer's table packer.

## Related

- [0351](0351-the-renderer-core-and-materials-stay-independent-of-the-application.md) — renderer core stays independent.
- [0247](0247-a-rectangular-light-is-a-face-at-watts.md) — a rectangle emits along local `-Z`.
- [0039](0039-point-lights-use-watts-and-inverse-square-falloff.md) — point lights in watts.
- [0096](0096-the-data-format-has-no-past.md) — the schema bump deletes older loaders.
