# Standard HDRI environment maps

This folder is Z3L's bundled set of equirectangular HDRI maps, provided by the project owner for
the standard HDRI picker in the Render place. They are project assets, not third-party works; no
external attribution or third-party licence applies.

Every file is a Radiance RGBE `.hdr` picture (`#?RADIANCE`, `FORMAT=32-bit_rle_rgbe`, 2048 × 1024,
equirectangular, `-Y` rows). `previews/<stem>.rgba` holds the 64 × 32 raw 8-bit RGBA thumbnail
derived from the matching `.hdr` for the standard HDRI picker in the Render place.

## Basic lighting set

| File | UI name (ru) | UI name (en) |
|---|---|---|
| `01_bright_daylight.hdr` | Нейтральный дневной | Bright daylight |
| `02_overcast_soft.hdr` | Пасмурный мягкий | Overcast soft |
| `03_warm_sunrise.hdr` | Тёплый рассвет | Warm sunrise |
| `04_blue_hour.hdr` | Сумерки | Blue hour |
| `05_dark_studio_softboxes.hdr` | Тёмная студия | Dark studio softboxes |
| `06_high_key_studio.hdr` | Светлая студия | High-key studio |
| `07_golden_window_light.hdr` | Тёплый оконный свет | Golden window light |
| `08_rainy_cool_day.hdr` | Дождливый день | Rainy cool day |

## Material and reflection studio set

Six studio maps for evaluating furniture materials and reflections (`radiance_hdri_reflection_studio`):

| File | UI name | Useful for |
|---|---|---|
| `09_vertical_strip_reflections.hdr` | Vertical Strip | Vertical facades, gloss (`Вертикальные фасады, глянец`) |
| `10_horizontal_strip_reflections.hdr` | Horizontal Strip | Worktops, shelves, edges (`Столешницы, полки, кромки`) |
| `11_overhead_softbox_and_sides.hdr` | Overhead Softbox | Even material evaluation (`Равномерная оценка материалов`) |
| `12_four_corner_reflection_studio.hdr` | Four Corner Studio | Geometry, rounds, hardware (`Геометрия, скругления, фурнитура`) |
| `13_warm_cool_split_studio.hdr` | Warm / Cool Split | Wood and metal colour rendering (`Цветопередача древесины и металла`) |
| `14_satin_material_studio.hdr` | Satin Material | Matte and satin surfaces (`Матовые и сатиновые поверхности`) |

Recommended checks: facades — 09 and 12; wood decors — 13; matte coatings — 14.

## Technical notes

- Every map is stored in Radiance RGBE RLE (`32-bit_rle_rgbe`).
- Values are linear illumination radiance.
- The panoramas are procedurally generated: no objects and no geometry, only lighting.
- Each map's size stays within the parser limits in `crates/scene/src/environment.rs`.

The renderer reads only the Radiance `.hdr` format described in
`crates/scene/src/environment.rs`; these maps are bundled so a scene never depends on an external
Pictures folder.
