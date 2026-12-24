---
name: furniture-blueprint
description: "Turn observations or a furniture request into the mandatory Furniture Blueprint: semantic classes, status ledger, one dimensions and coordinate parts table, checks and blocking questions. Required before any CAD command."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: furniture-blueprint
---

# Build the Furniture Blueprint first

1. **No CAD command before this gate passes.** Never build directly from an image or guess.
2. **Statuses:** `CONFIRMED` (read/stated), `INFERRED` (visible-context deduction), `UNKNOWN`;
   `INFERRED` never becomes `CONFIRMED` silently.
3. **Never invent a part to close arithmetic.** If `1120+560+1120+4*16=2864` vs `2964`, the
   100 mm remainder is `UNKNOWN` -> blocking question, never a filler/wall/extra board.
4. **One calculation table.** Compute once with `calculate`, store in the Blueprint, reuse;
   recompute only when a `CONFIRMED` input changes.
5. **Loop cap:** at most 2 interpretation passes per ambiguous item and 1 recalculation per
   disputed chain per changed input; then mark `UNKNOWN` and ask.
6. In Plan mode produce only the plan/Blueprint and questions; never call `command_batch`.

## 1. Semantic recognition (real Z3L classes)

| Visible object | Class | Required construction |
|---|---|---|
| Whole piece | product `10.01.03` tall / `10.01.01` base / `10.01.02` wall / `10.01` cabinet | frame + envelope |
| Side/divider/post | `10.10` upright | vertical panel |
| Shelf/bottom/top/roof | `10.11` horizontal | panel; count/opening explicit |
| Back | `10.12` back | back panel |
| Door | `10.20/10.21` hinged, `10.22/10.23` sliding, `10.24/10.25` lift-up | component + gap/opening |
| Drawer | `10.30/10.31` made/bought; front `10.26/10.27`; box `10.13` | complete assembly (front+sides+bottom+back, runners if modelled) |
| Mezzanine | upper compartment/assembly | own bottom and top/roof, never a shelf/roof substitute |
| Rail/rod | `20.06` hanging rail | linear part or limitation |
| Plinth | `20.02` board or `object.plinth.create` run | follow `furniture-components` |
| Worktop/cornice/wall | `20.01/20.03/20.04` | linear board |
| Filler/dobor | `20.07` filler | only `CONFIRMED`/asked; never hides a mismatch |

A labelled drawer without full parts is missing, not a shelf gap; an opening with no child is free space; an unmatched label is `UNKNOWN` -> ask.

## 2. Uncertainty and contradiction ledger

Record each fact as `{value,status,source,evidence}`. Structural `UNKNOWN` (size, unit, bay count,
section bounds, door type, sliding system, gap rule, missing part) is blocking. Non-blocking
`ASSUMED` values come from catalogue/scene settings with reason, for confirmation. Total, bay and
height chains close in whole mm (<=0.5 mm). Material, thickness and gaps come from catalogue,
sheet or settings; never invent a standard. Record implied assemblies with their rule; never guess
hidden parts.

## 3. Geometry planning

Z3L frame: origin at product base minimum corner; `+X` width, `+Y` depth, `+Z` height; front view
from `+Y`, viewer-left is `+X`. Placement is `{"translation":[x,y,z],"rotation":[x,y,z,w]}`,
identity `[0,0,0,1]`; translation and `panel.create.standard.at` are mm; `Length` fields are
micrometres (read schema via `command_list`). Depth includes fronts; spacing is a clear opening;
stances `shelf`, `post`, `wall`; thickness is the material's third side. Write one dimensions
table and one parts table (row: id, role, class, parent/group, material, thickness, `x/y/z` min
and size, stance, status) using `calculate`. Derive coordinates once; never retype numbers.

## Furniture Blueprint schema

```json
{
  "schema": "z3l.furniture-blueprint/1", "units": "mm",
  "products": [{"id":"P1","name":"wardrobe","class":"10.01.03",
    "envelope":{"x":2964,"y":600,"z":2932,"status":"CONFIRMED"},
    "construction":{"door_type":"hinged","gaps":[],"two_sided":false,"status":"CONFIRMED"}}],
  "sections": [{"id":"S1","product":"P1","x0":0,"x1":1120,"status":"CONFIRMED"}],
  "spaces": [{"id":"A1","section":"S1","kind":"mezzanine","z0":2500,"z1":2932,
    "bottom_part":"p-mez-bottom","top_part":"p-roof","status":"CONFIRMED"}],
  "components": [{"id":"D1","kind":"drawer","space":"S1-lower","class":"10.30","front_class":"10.26",
    "parts":["p-d1-front","p-d1-side-l","p-d1-side-r","p-d1-bottom","p-d1-back"],
    "height_mm":226,"status":"INFERRED","blockers":["confirm drawer construction"]}],
  "dimensions": [
    {"id":"D1","value":2964,"unit":"mm","measures":"overall width","view":"front","status":"CONFIRMED","evidence":"top chain"},
    {"id":"D2","value":100,"unit":"mm","measures":"unresolved remainder","status":"UNKNOWN","evidence":"2964-2864"}],
  "parts": [{"id":"p-left","role":"upright","class":"10.10","product":"P1","group":"carcass",
    "material":"board","thickness_mm":16,"length_mm":2000,"width_mm":600,"at_mm":[0,0,0],
    "stance":"post","edge_band":[],"status":"CONFIRMED"}],
  "checks": [{"name":"width_chain","expression":"1120+560+1120+4*16","result":2864,"expected":2964,"ok":false,"status":"UNKNOWN"}],
  "assumptions": [{"id":"S1","value":"...","text":"...","requires_confirm":true}],
  "questions": [{"id":"Q1","blocking":true,"text":"What occupies the remaining 100 mm?"}],
  "next": "furniture-validation"
}
```

## Pre-build gate

Pass only if: every product/section/space is listed; width/height chains close (<=0.5 mm); every
drawer has all parts; every mezzanine has own bottom and top; every part has class,
material/thickness and source; no unapproved filler/invented part; all blocking questions
answered. Else stop and present gaps and questions.
