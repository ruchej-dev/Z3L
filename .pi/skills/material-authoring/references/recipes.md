# Starting records for common furniture materials

Each recipe lists the fields to set from the window's defaults; every recipe keeps emission off,
`metallic = 0` unless named, and `absorption = [0,0,0]` unless named. Copy the values into the
material window, Save, then check the preview and a small render. Tune one channel at a time.

## EGGER-style decor board (H1277 ST9 Light Oak and siblings)

```
name: EGGER H1277 ST9 Light Oak      group: Wood
base.colour: [1, 1, 1]               (the scan is the albedo)
base.roughness: 0.55                 (matte-satin furniture laminate)
base.metallic: 0
base.ior: 1.50
base.specular: 0.35
base.sheen: 0.05–0.15  sheen_roughness: 0.4  sheen_tint: [1, 1, 1]
decor: textures/egger-h1277-st9.png   width 1300 mm   height 2800 mm
decor.fibre: height                   projection: planar
normal: textures/egger-h1277-st9-normal.png, strength 0.8
roughness_noise: grain, strength 0.12, scale 1500 µm
coat: off (add a satin coat for varnished fronts, not for raw laminate)
```

Mistakes to avoid: `colour` other than white darkens the scan; `fibre = width` runs the grain across
upright doors; `sheen_tint` like [0,1,1] paints a cyan rim; `emission_strength` at 1000 with a black
emission is a leftover — set it to 0; a coat with `gloss = 100`, `ior = 4` is a mirror, not a lacquer
(use 1.5–1.6 and gloss 50–90).

## Brushed stainless steel (handles, appliances, kickboards)

```
name: Steel brushed                  group: Metal
base.colour: [0.60, 0.60, 0.61]      metallic: 1.0
base.roughness: 0.34                 ior: 1.50
roughness_noise: brushed, strength 0.20, scale 2000 µm
normal: brushed normal strength 0.4 (optional)
coat: off
```

If it reads as grey plastic, `metallic` is not 1 or roughness is above 0.5. If it looks like a
mirror, raise roughness or reduce the normal strength.

## Golden brass / bronze hardware

```
brass: colour [0.888, 0.789, 0.434]  metallic 1.0  roughness 0.22
bronze: colour [0.714, 0.428, 0.181] metallic 1.0  roughness 0.30
aged bronze: roughness 0.45 + roughness_noise fine 0.15, scale 150 µm
```

## White satin melamine cabinet board

```
name: Melamine white satin           group: Laminate
base.colour: [0.82, 0.82, 0.80]      roughness 0.42  metallic 0  ior 1.52  specular 0.45
roughness_noise: fine, strength 0.08, scale 250 µm
coat: off (or coat weight 0.35, gloss 55, ior 1.52 for a lacquered front)
```

A pure [1,1,1] white paint clips under a bright key light; 0.82–0.88 reads white on camera.

## Painted MDF front (matte / satin)

```
name: Paint sage green satin          group: Paint
base.colour: [0.36, 0.43, 0.32]       roughness 0.48  metallic 0  ior 1.50  specular 0.35
roughness_noise: fine, strength 0.10, scale 180 µm
bump: 0.05 (or a light normal map strength 0.25)
coat: off; for a lacquered front add coat weight 0.7, gloss 70, ior 1.54
```

## Clear / frosted / tinted glass

```
clear:   transmission 1.0  ior 1.52  roughness 0.02  colour [0.96, 0.98, 1.0]
frosted: transmission 1.0  ior 1.52  roughness 0.45  colour [0.96, 0.98, 1.0]
bronze:  transmission 1.0  ior 1.52  roughness 0.02  absorption [0.12, 0.18, 0.45]
```

## Wallpaper and upholstery

```
wallpaper: colour [0.82, 0.78, 0.68]  roughness 0.82  specular 0.2  sheen 0.0
decor: textures/wallpaper_stripes.png  width 600 mm  height 600 mm  fibre width
fabric:    colour [0.42, 0.40, 0.38]  roughness 0.88  sheen 0.25  sheen_roughness 0.5
sheen_tint [0.9, 0.88, 0.85]; decor weave 40–80 mm; normal strength 0.3
```

## Concrete / stone countertop

```
granite: colour [0.30, 0.30, 0.31]  roughness 0.42  specular 0.4
roughness_noise: cloud 0.15, scale 1200 µm; pores 0.10 at 200 µm (one noise channel only)
decor: tileable slab 900 mm; normal strength 0.35
```

## Emission and lamps

```
lamp lens: base colour [1, 0.92, 0.8]  roughness 0.4  emission [1, 0.85, 0.65]  emission_strength 8
```

Place a `light` node for actual illumination; emission only makes the lens glow.

## Verification checklist

1. Save the record; confirm the list chip shows the decor picture (not a white square) and `*` on an
   overridden standard record.
2. Orbit and zoom the preview; the sphere shows grazing reflection, the cube shows box projection,
   the plane shows tile scale and grain.
3. Trace a small render (the render place draft or `z3l materials preview --id <id> --out <png>`);
   check grain direction on upright doors and no speckle on glossy fronts.
4. Reset an experiment: Reset discards a workspace draft; on a standard record it removes the
   workspace override and returns the embedded record.
5. If a channel is wrong, change only that channel and re-save; the shell keeps the previous
   `library.json` as `library.json.bak`.
