# Third-party attributions

Z3L uses permissively licensed dependencies. This file records components that are
vendored, bundled or otherwise shipped with the product; ordinary crates.io dependencies keep
their licenses in the Cargo registry and are not repeated here.

| Component | Where | License | Copyright | Notes |
|---|---|---|---|---|
| `truck` (modeling, geometry, topology, meshalgo, polymesh, base, geotrait) | Cargo dependencies | Apache-2.0 | RICOS Co., Ltd. and contributors | Geometry kernel; only `kernel-truck` may use it. |
| `truck-shapeops` 0.4.0 | `vendor/truck-shapeops` | Apache-2.0 | RICOS Co., Ltd. and contributors | Vendored from <https://github.com/ricosjp/truck>. Rust source unchanged; Cargo.toml narrows `truck-meshalgo` features to `analyzers` and `tessellation` to exclude the VTK/C compression stack. See `PATCH.md`. |
| K3-Mebel wiki corpus (`k3_wiki_cache.jsonl`) | `k3Wiki/` | No licence stated by the publisher | K3-Mebel and the authors of `wiki.k3-mebel.ru` and `wikimacro.k3info.ru` | The owner's own collection of the program's public documentation, checked in as research prior art: no crate, test, program path or shipped asset reads it. It is cited in `plan/notes/<ID>.md`, never copied into the product (§4.6). See `k3Wiki/README.md`. |
| Learned denoiser weights (`crates/final/assets/denoiser.bin`) | `crates/final/assets/denoiser.bin`, embedded in the `final` crate | MIT | Z3L contributors | 14 KB Z3LD weight asset for the WGSL residual denoiser (Y20), trained by `crates/final/examples/train_denoiser.rs` on this project's own tracer renders; licence and provenance in `crates/final/assets/denoiser.LICENSE.txt`. |
| Standard HDRI environment maps (`assets/hdr/*.hdr`) | `assets/hdr/` | Project asset (owner-provided) | Z3L project / owner | Fourteen equirectangular 2048×1024 Radiance RGBE maps (eight basic lighting and six reflection/material studio maps) and their 64×32 raw RGBA picker thumbnails under `assets/hdr/previews/` bundled for the standard HDRI picker; provenance in `assets/hdr/README.md`. |
