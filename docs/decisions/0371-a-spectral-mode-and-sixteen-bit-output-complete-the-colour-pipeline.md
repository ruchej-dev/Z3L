# 0371 — A spectral mode and sixteen-bit output complete the colour pipeline

Date: 2026-12-21
Status: Accepted

## Context

The tracer integrates linear RGB and writes an eight-bit PNG (ADR 0210, 0243, 0368). That caps
wavelength-dependent glass behaviour and leaves the photographic pipeline without a higher-precision
output. The task Y35 asks for an opt-in spectral transport and 16-bit PNG/TIFF output while the RGB
default stays byte-identical. The tracer is a WGSL path tracer on a device with eight storage
bindings and a fixed uniform; the cost of a spectral path must be paid only when the switch is on,
and the output formats must add no new dependency.

## Decision

- **Spectral transport is one wavelength per path, opt-in.** `Settings::with_spectral(true)` sets the
  shader's `spectral` uniform word. Each sample of a pixel draws a wavelength uniformly from
  380..780 nm (hashed from the pixel seed and sample index, so RGB mode consumes no extra random
  dimension). The path carries a scalar spectral throughput; scene RGB colours are evaluated at that
  wavelength through a partition-of-unity basis anchored at blue, green and red, so white stays flat.
  Material albedo, absorption, sheen and coat tint, emitted radiance and every light and environment
  colour are converted to the scalar at the path's wavelength. Glass panes evaluate a Cauchy-like
  index `n(λ) = ior + dispersion · ((550/λ)² − 1)` (clamped at 1) with their absorption scalar at
  `λ`; continuous dispersion replaces the RGB three-channel channel choice while spectral mode is on.
- **The wavelength response is clipped and normalised.** The CIE 1931 2° observer (Wyman et al. 2013
  analytic fit) is converted to linear sRGB and clipped at zero, then scaled per channel so its mean
  over the band is `(1, 1, 1)` (constants `[2.2703711, 3.466611, 3.6597808]`). At the end of a path
  the scalar radiance is multiplied by that wavelength's response and accumulated in linear RGB. A
  flat unit spectrum therefore integrates to white, and a neutral fixture agrees with RGB transport
  within the stated 12 % mean-per-channel tolerance at 256 samples.
- **RGB mode is byte-identical.** Every spectral branch is guarded by `camera.spectral.x != 0`; with
  it clear the shader reads no wavelength, converts no colour and multiplies by `(1, 1, 1)`, so the
  existing path is unchanged. The CPU copy of the curve in `crates/final/src/spectral.rs` is the
  reference for unit tests.
- **Spectral combinations are named refusals.** Spectral mode cannot share a run with the photon
  map, a light mix, a direct-light reservoir or the learned denoiser, each of which has no wavelength
  channel; `FinalError::SpectralIncompatible` names the feature. RGB with those switches is unchanged.
- **16-bit PNG and TIFF share the eight-bit look.** `Format::{Png8, Png16, Tiff16}` parses the CLI's
  `--format` word and refuses anything else with `FinalError::OutputFormat` naming the word and the
  accepted forms. `Image::to_rgba16` applies the same exposure, look and sRGB transfer function as
  the eight-bit writer and quantises to 65 535. The PNG encoder sets the png crate to 16-bit RGBA;
  the TIFF encoder writes an uncompressed little-endian baseline TIFF with ten IFD entries and one
  RGB16 strip, so no codec dependency is added. Both go through the same atomic rename as `save`.
- **Surface.** The CLI `z3l render` gains `--spectral` and `--format png|png16|tiff16`; `render-batch`
  keeps the RGB PNG defaults. The render place and the document format are untouched.

## Measurement

- `spectral.rs` unit tests: the response integral over 380..780 nm averages to one within 0.2 % per
  channel, the upsampling basis sums to one, white is flat at every wavelength, and dispersion bends
  blue more than red while staying at or above 1.
- `device_tests::spectral_mode_agrees_with_rgb_on_a_neutral_fixture_within_stated_tolerance`: the
  64 × 48 fixture at 256 samples stays within 12 % of RGB on every channel mean.
- `device_tests::spectral_dispersion_produces_ordered_fringes_that_without_dispersion_or_in_rgb_do_not`:
  the paned floor with dispersion 0.3 at 128 samples yields ordered red < green < blue edge columns
  at least two columns apart, while dispersion 0 gives one edge in both spectral and RGB modes.
- `image::tests::sixteen_bit_output_round_trips_linear_values_at_the_expected_bit_depth`: two linear
  samples that band on the eight-bit grid stay distinct in 16-bit, and both PNG and TIFF decode back
  to the exact 16-bit values (`to_rgba16`). The hostile-format test names `exr`, `jpg`, `tiff32` and
  `PNG16` and asserts the accepted names in the sentence.

## Consequences

- A spectral path is roughly as expensive as an RGB path (one wavelength scalar, no extra dimensions)
  but carries chromatic noise: a single wavelength gives the full channel response, so a spectral
  render at the same sample count is noisier than RGB until the wavelength samples average. The
  neutral fixture comparison uses 256 samples; prints should use more.
- The clipped response trades a small colour-accuracy loss (negative XYZ-to-RGB lobes are clipped and
  renormalised) for non-negative per-sample radiance that does not bias the sample clamp.
- Spectral mode is mutually exclusive with the photon map, light mix, reservoir and learned
  denoiser; lifting one of those requires carrying a wavelength channel through its buffers.
- Sixteen-bit files are the same display-referred picture, not a linear EXR; an HDR/linear format
  remains a later decision. TIFF saves are uncompressed RGB16 and larger than PNG.
- The primary checkout adds this ADR's row in `docs/decisions/README.md`, the `plan/map.md` anchors
  and the `CHANGELOG.md` line after the stream merge.
