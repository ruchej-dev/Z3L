# Material and finish look

The render reads the same workshop material library the editor does. A board's colour, decor,
specular, roughness and grain direction decide most of the picture's realism before any light is
staged.

## Read the library first

```sh
target/debug/z3l materials --short
target/debug/z3l materials --name egger --short
target/debug/z3l query <scene.z3l> render_materials --compact
target/debug/z3l query <scene.z3l> nodes --missing-material --jsonl
```

Material ids in `node.material.set` are the render library's global numbers (for example
`1000040`, `1000033`, `1000036`), **not** catalogue `ItemId`s. The standard library is embedded in
the build (`crates/materials/assets/standard/library.json`); the workshop's own library lives
beside the settings file and keeps its pictures next to it. A library that cannot be read is a
report line, and the render falls back to placeholder tones — check the render report when colours
look flat.

## Assign and orient

- `node.material.set` takes a `node` (a panel or an object, never a container) and a `material`
  library id. Use `node.material.set_many` for a whole list in one undo entry.
- Panels usually want one coherent scheme: bodies and shelves one wood, fronts another, back panels
  lighter, countertops and table tops darker, cornices and plinths a trim colour. Objects get their
  own (stainless steel, black glass, ceramic, aluminium, brass or nickel, glass).
- A band drawn on a panel shares the panel's surface in the render, so assigning the panel covers
  its edges; `panel.edge_banding.set` is for catalogue edge banding, not a colouring trick.
- Texture direction: `node.decor_direction.set` with `direction` `along_length` (grain along local
  +X, 0°), `along_width` (local +Y, 90°) or `{"angle": <millidegrees>}` anticlockwise from length;
  `null` clears it back to the material record's default. The material record names its picture's
  fibre axis (`width` or `height`); a portrait EGGER scan has `height`, so `along_length` gives
  vertical grain on an upright door, while square standard wood pictures are `width`. A blanket
  90° rotation breaks wallpaper stripes — set direction per panel/record, not globally.

## Finish channels that change the look

- **Roughness / specular**: glossy lacquer or varnished boards need a low roughness and a specular
  lobe; matte laminate and painted plaster stay rough. A rough specular surface with a dense normal
  map speckles at low samples (see `visual-render-check`).
- **Emission**: practicals can be geometry with an emissive material, but the light itself comes
  from a `light` node; an emissive board does not light the room.
- **Sheen / bump / normal**: sheen softens grazing angles on fabric-like finishes; bump and normal
  maps add micro-relief but exaggerate at grazing angles and in small tiles. Keep normal strength
  modest on boards whose grain already comes from the decor picture.
- **Decor mapping**: tile scale, offset, projection and quarter turn live on the material record
  and can be overridden per node; a grain tile that is too large reads as plastic, too small as
  noise.

## Practical order

1. Make sure every visible panel and object has a render material (`--missing-material` empty).
2. Fix grain direction on upright fronts and along countertops before judging the light.
3. Stage lights and camera, then adjust only the finish channels that still look wrong (for
   example the fridge steel roughness or the window frame colour).
4. If a finish change needs a library edit, back up the library file first; the headless library
   edit/preview task is `U194`, so until then prefer scene recipes that assign existing records.

## Diagnostics to separate

- All-grey or flat-coloured boards → library not read or no render material assigned.
- Grain running across a door or along its height → `node.decor_direction.set`, not lighting.
- Large dark noisy patches where two boards meet → coplanar faces, not roughness; fix geometry
  (offset about 1 mm or remove the duplicate).
- Speckle only on glossy panels → roughness/normal interaction or sample count; crop and raise
  samples before changing the material.
