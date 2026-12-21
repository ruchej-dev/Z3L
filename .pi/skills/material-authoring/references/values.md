# Physical starting values

Ranges are for the Z3L record fields: linear RGB `colour`, `roughness` 0..1, `metallic` 0..1,
`ior`, `transmission` 0..1, `absorption` per millimetre (linear RGB), `specular` 0..1, `sheen` 0..1,
`bump` 0..1, `normal.strength` 0..2, coat `gloss` 0..100 percent. They are measured approximations
from public PBR references (Blender Principled BSDF, Filament materials guide, physically based
value tables); tune them against the preview and the render.

## Metals (metallic = 1)

`colour` is the normal-incidence reflectance F0 in linear RGB; `roughness` is the polish.

| Metal | F0 linear RGB | Roughness |
|---|---|---|
| Gold | 1.000, 0.766, 0.336 | 0.12–0.30 |
| Silver | 0.972, 0.960, 0.915 | 0.08–0.25 |
| Aluminium | 0.913, 0.921, 0.925 | 0.15–0.40 |
| Nickel | 0.660, 0.609, 0.526 | 0.15–0.35 |
| Bronze | 0.714, 0.428, 0.181 | 0.20–0.45 |
| Brass | 0.888, 0.789, 0.434 | 0.15–0.35 |
| Copper | 0.955, 0.638, 0.538 | 0.15–0.35 |
| Iron / steel | 0.560, 0.570, 0.580 | 0.25–0.50 |
| Chrome | 0.550, 0.556, 0.554 | 0.05–0.15 |
| Black anodised | 0.050, 0.050, 0.055 | 0.25–0.45 |
| Brushed stainless | 0.600, 0.600, 0.610 | 0.30–0.45 |

Use `roughness_noise` pattern `brushed`, strength 0.15–0.25, scale 1500–4000 µm for brushed metal;
`fine`, strength 0.08–0.15, scale 80–250 µm for cast or powder-coated metal.

## Dielectrics: IOR and specular

| Material | IOR | `specular` | Roughness |
|---|---|---|---|
| Water | 1.33 | 0.5 | 0.0 |
| Glass (soda-lime) | 1.50–1.52 | 0.5 | 0.0–0.15 |
| Acrylic / PMMA | 1.49 | 0.5 | 0.05–0.25 |
| Polycarbonate | 1.58 | 0.5 | 0.15–0.35 |
| ABS / PVC | 1.46–1.54 | 0.4–0.5 | 0.30–0.60 |
| Melamine laminate | 1.50–1.55 | 0.4–0.5 | 0.30–0.60 |
| Alkyd / acrylic paint | 1.45–1.55 | 0.2–0.4 | 0.35–0.70 |
| Lacquer (coat) | 1.50–1.60 | — | gloss 50–95 % |
| Varnish (coat) | 1.52–1.62 | — | gloss 65–90 % |

`specular` 0 is the matte board of older records; it is not physically zero reflection. Prefer
0.3–0.5 for a normal dielectric, and a **coat** for a clear lacquer layer.

## Wood, laminate and wood-based boards

| Surface | Colour (linear) | Roughness | Sheen | Notes |
|---|---|---|---|---|
| Oak veneer | 0.55, 0.38, 0.20 | 0.55–0.75 | 0.0–0.1 | decor scan, fibre along grain |
| Pine | 0.72, 0.55, 0.32 | 0.60–0.80 | 0.0–0.1 | slight resin variation |
| Walnut | 0.28, 0.18, 0.10 | 0.50–0.70 | 0.0–0.1 | darker scan, lower colour |
| Melamine / laminate | 0.45–0.80 | 0.35–0.65 | 0.0–0.15 | tile 600–1300 x 2800 mm |
| MDF raw | 0.42, 0.32, 0.22 | 0.80–0.95 | 0.0 | fine noise, no decor |
| Plywood edge | 0.58, 0.45, 0.28 | 0.75–0.90 | 0.0 | stripes along layers |

Wood grain is anisotropic: a 600 x 2800 mm EGGER scan is `fibre = height`; a square 512 x 512
procedural grain with horizontal fibres is `fibre = width`. Roughness noise: `grain`, strength
0.10–0.25, scale 800–3000 µm. Normal strength 0.3–0.7. Bump 0.05–0.25 or leave 0 when a normal map
is used.

## Glass and transparent media

- Clear glass: `transmission = 1`, `ior = 1.50–1.52`, `roughness = 0..0.03`, `colour` white.
- Frosted glass: `roughness = 0.35–0.60`, same transmission; the blur comes from roughness.
- Tinted glass: keep `colour` near white and use `absorption` per millimetre. A 6 mm pane of bronze
  or grey glass is `absorption` around 0.05–0.4; a strongly coloured antique glass around 0.5–2.
- Mirror: a metal (`metallic = 1`) with `roughness = 0.02–0.08` is more robust than transmission
  with a high IOR, or a base with a single-sided reflective surface.
- A door glass pane needs a thin panel or object with glass material and a frame; do not put
  transmission on a solid board that is not meant to be transparent.

## Paint, wallpaper, fabric and stone

| Surface | Roughness | Specular | Sheen | Decor / noise |
|---|---|---|---|---|
| Matte wall paint | 0.75–0.90 | 0.15–0.25 | 0.0 | `fine` strength 0.08–0.15, scale 300–1200 µm |
| Satin paint | 0.35–0.50 | 0.30–0.45 | 0.0 | `fine` 0.05–0.10, scale 100–400 µm |
| Gloss paint / enamel | 0.10–0.25 | 0.40–0.50 | 0.0 | coat gloss 70–90 |
| Wallpaper | 0.70–0.90 | 0.15–0.30 | 0.0–0.15 | tile 500–1000 mm; paper texture noise |
| Fabric / upholstery | 0.80–0.95 | 0.10–0.25 | 0.15–0.40 | weave decor; sheen tint near cloth colour |
| Ceramic tile | 0.15–0.35 | 0.40–0.50 | 0.0 | generated pattern; optional normal |
| Granite / stone | 0.35–0.55 | 0.30–0.45 | 0.0 | scan or noise; `pores` 0.1–0.2 |
| Concrete | 0.70–0.90 | 0.20–0.35 | 0.0 | `cloud` + `fine` noise |

## Coat presets

| Effect | weight | gloss | ior | tint |
|---|---|---|---|---|
| Satin lacquer | 0.5–0.8 | 35–55 | 1.52 | [1,1,1] |
| Semi-gloss lacquer | 0.7–0.9 | 60–75 | 1.54 | [1,1,1] |
| High-gloss lacquer | 0.9–1.0 | 85–95 | 1.55–1.58 | [1,1,1] |
| Aged / amber varnish | 0.6–0.9 | 55–80 | 1.55 | [1.0, 0.93, 0.82] |
| Soft-touch matte | 0.3–0.5 | 15–30 | 1.50 | [0.95, 0.95, 0.95] |

## Decor tile sizes

- Board scan: the vendor's stated sheet sample size (EGGER decors in this tree are 1300 x 2800 mm).
- Laminate flooring: 1200–1400 x 180–250 mm per plank in the picture, or one plank per tile.
- Wallpaper: one repeat 300–700 mm wide, 500–1000 mm high.
- Tile / stone: one slab 600–1200 mm across.
- Fabric: one weave repeat 20–100 mm, or a seamless cloth scan at 300–600 mm.
- Geometry rule of thumb: with `planar` projection the tile axes follow panel local X/Y; turn the
  node's decor direction rather than rotating the record for every furniture piece.

## Emission

- Off: `emission = [0,0,0]` and `emission_strength = 0`.
- A small practical lens: colour near the lamp's CCT, strength 5–50; a lamp needs a `light` node in
  the scene for its illumination, an emissive surface alone lights only the pixels it covers.
