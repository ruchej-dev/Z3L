# 0343. A pixel keeps one scramble, a light is sampled once, and a dead lamp is not a light

- Status: Accepted; fixes the noisy and uneven grain the owner measured under scene lights
- Date: 2026-12-19

## Context

A uniform studio gave even, pleasant grain, while a single sun, a strip light or the whole kitchen
gave blotchy, non-uniform grain and black dots. Three independent errors in the light path caused
it:

1. The shader seeded the Sobol scramble with `full_pixel ^ (sample + 1)`, so every sample moved
   every point independently; the low-discrepancy net was white noise (its own module says the
   seed must stay fixed per pixel and dimension).
2. `authored_lighting_with` adds each area light as a centre point for the viewport, since the
   viewport has no area shading, and the final tracer used that `points` list unchanged beside
   `areas`. Every window and strip was counted twice: once as a noisy rectangle and once as a hard
   delta point at its centre.
3. The point-light upload skipped dead lamps (`power <= 0`) without compacting the array, so the
   alias table read the empty prefix while later lit lamps sat past it. Dead area lights were
   uploaded as zero-radiance rectangles that still intercepted rays, and a proxy could sit among
   the point lights.

The pulse also showed that filtering five samples into a smooth à-trous picture makes large
blotches; a handful of samples has no error bar, and the grain is the better picture.

## Decision

- **One seed per pixel.** `pixel_seed = hash(full_pixel * 0x9e3779b9u)`, fixed across every sample
  of that pixel; the sample index enters only the Sobol word, so every prefix of a power-of-two
  sample count is a net. A shader guard test fails if the seed mentions `sample`.
- **An area light is sampled as its rectangle only in the final render.** `scene::PointLight`
  carries `proxy: bool`; the viewport's area-centre point is `proxy: true`, and `final`'s layout
  skips proxies when packing point lights. The viewport keeps shading from points as before.
- **Dead lamps are no light at all.** The point packer validates first, then skips `power <= 0`
  and proxies and writes compact slots so the alias table's shares match the stored indices; the
  area layout skips `power <= 0` and a zero-area face, so an off window neither appears in the
  alias table nor intercepts a path as a black rectangle.
- **The global light is explicit and off by default** (ADR 0342), so authored lights are the whole
  lighting unless the maker turns the global fill on.
- **Below `MIN_SAMPLES`, Denoise leaves the raw samples alone.** A pixel with fewer than 32 samples
  takes no filtered value; its grain is shown rather than smeared into a blotch. At 32 and above the
  variance-guided blend is as before.

## Consequences

- Scrambled Sobol sampling now converges at its designed rate; a simple light draw is stratified
  over the samples and raw grain is much lower at the same count.
- A scene with windows or light strips loses the double-counted centre point: brightness drops to
  the authored power and the hard proxy shadow disappears.
- Turning a lamp to zero watts is equivalent to hiding it for the final render; a light's row in
  the render place still uses the session visibility flag (ADR 0342).
- The first device denoiser test now measures that 128 samples stay close to the reference instead
  of demanding a tenth of the error away, because the raw net is already near the reference; the
  split comparison runs at 32 and 64 samples where the filter has an error bar to work with.
