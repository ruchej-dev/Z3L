# Standard HDRI environment maps

This folder is Z3L's bundled set of equirectangular HDRI maps, provided by the project owner for
the standard HDRI picker in the Render place. They are project assets, not third-party works; no
external attribution or third-party licence applies.

Every file is a Radiance RGBE `.hdr` picture (`FORMAT=32-bit_rle_rgbe`, 2048 × 1024, `-Y` rows):

| File | UI name |
|---|---|
| `01_bright_daylight.hdr` | Bright daylight |
| `02_overcast_soft.hdr` | Overcast soft |
| `03_warm_sunrise.hdr` | Warm sunrise |
| `04_blue_hour.hdr` | Blue hour |
| `05_dark_studio_softboxes.hdr` | Dark studio softboxes |
| `06_high_key_studio.hdr` | High-key studio |
| `07_golden_window_light.hdr` | Golden window light |
| `08_rainy_cool_day.hdr` | Rainy cool day |

The renderer reads only the Radiance `.hdr` format described in
`crates/scene/src/environment.rs`; these maps are bundled so a scene never depends on an external
Pictures folder.
