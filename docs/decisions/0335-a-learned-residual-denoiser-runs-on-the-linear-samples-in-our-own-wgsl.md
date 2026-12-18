# 0335. A learned residual denoiser runs on the linear samples in our own WGSL

- Status: Accepted; implements Y20
- Date: 2026-12-18

## Context

At 16 to 32 samples a final render is grainy, and the edge-avoiding à-trous filter softens a board's
decor when it widens. A blind image network measured outside the tree on the 8-bit PNG lifted
PSNR/SSIM against a 320-sample reference, but it needs the tone-mapped file, its weights are 74 MB
and it is not ours to ship as is. The tracer already has the facts a denoiser needs before the filmic
curve: the linear samples, their variance and the guide (albedo, shading normal, distance).

## Decision

- **A compact guide-aware residual network in our own WGSL.** `crates/final/src/neural.rs` uploads
  one `PixelFeature` per pixel (filtered radiance and noise scale, raw mean radiance, clamped albedo
  and normalised distance, unit normal) and `crates/final/src/neural.wgsl` computes the residual in
  one compute pass, tiled 256 by 256 with a one-pixel halo through reusable buffer(s). Every pixel
  loops a three by three patch of sixteen `tap_input` features: tanh-normalised raw-minus-filtered
  noise, filtered differences from the centre, noise ratio, albedo/normal/distance differences and
  the guide's edge stop. A 24-unit ReLU hidden layer predicts three residual units added to the
  à-trous picture scaled by the pixel's own luminance (`max(luminance(filtered), 0.01)`). The output
  layer starts near zero, so the network refines the wavelet filter instead of replacing it, the
  à-trous filter stays as the fallback and the pass is deterministic (one invocation per pixel,
  fixed tap order, no atomics or shared state).
- **Fed what the tracer already keeps, before the tone map.** `Tracer::render` builds the same
  `denoise::Frame` of samples and guides the à-trous filter reads, takes its wavelet picture and
  runs the learned pass over it when `Settings::with_neural_denoise` is set. The pass is off by
  default and ignored while Denoise is off; with it off the render path is the wavelet path byte
  for byte. The learned picture is the "filtered" picture of `Pictures`, so the shared Denoise
  strength of Y23 blends it with the raw samples; the scene document, schema and file format do not
  change.
- **Weights are our own asset.** `crates/final/assets/denoiser.bin` is a 14 KB `Z3LD` container:
  a 24-byte header (magic, version 1, dimensions 16x9->24->3) and little-endian `f32` weights. The
  licence and provenance are in `crates/final/assets/denoiser.LICENSE.txt` (MIT, Z3L contributors)
  and one `ATTRIBUTION.md` row; a corrupt, truncated, wrong-version or non-finite asset is a
  `NeuralWeights` refusal. The weights were trained by `crates/final/examples/train_denoiser.rs`
  from this project's own tracer renders: four built-in procedural scenes plus, on the owner's
  machine, the `kitchen-photo.z3l` training dump the ignored app test writes. The loss combines a
  tone-map-weighted residual and the plain linear residual, each group normalised to its own scale,
  with a best-validation epoch split and a 0.7 shrink of the output layer (see the trainer and
  `plan/notes/Y20.md`). No third-party weights or data are shipped.
- **Refusals and bounds.** `TILE_SIDE = 256`, `MAX_TILE_SIDE = 1024`; a tile past the cap or larger
  than the adapter's `max_storage_buffer_binding_size` is `FinalError::NeuralTile` naming the pixel
  count and limit, and a shader that does not compile or a device that fails to run it is
  `FinalError::NeuralUnavailable` with the driver's words — never a black image. The host forward
  pass (`neural::forward`) is the specification the device test compares the WGSL against.
- **Surfaces.** One checkbox row `Learned denoise` (Ru `Нейрофильтр`) under Denoise in the Render
  place's Light card, off by default and disabled with a reason while Denoise is off, and the CLI
  flag `--neural-denoise` on `render` and `render-batch` (plus manifest key `neural_denoise`). The
  page owns no second field; labels are messages in `crates/text`.

## Measurements (2026-12-18)

Linear PSNR/SSIM against a 512-sample reference, wavelet picture vs the learned pass:

- Two-board fixture, 128x96, 16 spp: PSNR -16.49 -> -16.22 dB, SSIM 0.7881 -> 0.7905; 32 spp:
  PSNR -16.12 -> -15.54 dB, SSIM 0.8044 -> 0.8091; the join column is unchanged and every stripe
  edge on the four-paint fixture stays on the wavelet column.
- Owner's `kitchen-photo.z3l` through the scene camera, 320x240 (tone-mapped PNG): 16 spp PSNR 27.32
  -> 29.82 dB, SSIM 0.8028 -> 0.8733; 32 spp PSNR 29.94 -> 31.68 dB, SSIM 0.8743 -> 0.9165. At
  160x120 (the in-tree test): 16 spp 16.72 -> 18.06 dB and 0.7515 -> 0.7891; 32 spp 17.31 -> 18.73
  dB and 0.8047 -> 0.8213.
- Two runs of the pass are identical. The option off is the wavelet path (`frame.denoise()`) byte
  for byte, proved by the device test.

## Consequences

- Inference runs on the same borrowed wgpu device as the tracer before the look/tone map; the tile
  buffers bound it to about 4 MiB of features regardless of image size, and a 16 MP plate is
  processed in tiles (a few hundred small dispatches) rather than one large buffer.
- The shipped asset is 14 KB and reproducible by the documented two commands on a machine with a GPU
  adapter and the owner's scene; without the scene the trainer still runs on the built-in scenes but
  reproduces different weights, which the licence file states.
