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

1. **No CAD command before this gate passes.** Read topic `semantics.status-ledger` for statuses,
   contradiction handling, blocking questions and loop caps; never invent a part or filler to close
   an arithmetic remainder.
2. **One calculation table.** Compute once with `calculate`, store in the Blueprint, reuse;
   recompute only when a `CONFIRMED` input changes.
3. Read `semantics.drawing` for axes, sides, clear-opening spacing and depth-with-fronts, and
   `geometry.panels` for stances, thickness and coordinates.
4. In Plan mode produce only the plan/Blueprint and questions; never call `command_batch`.

## 1. Semantic recognition

Read class codes from `guide.classes`; never invent a class code. Common roles: product `10.01.03`
tall / `10.01.01` base / `10.01.02` wall / `10.01` cabinet / `70.01` general; `10.10` upright,
`10.11` horizontal, `10.12` back, `10.13` drawer box part; fronts `10.20`..`10.27`, drawers
`10.30`/`10.31`; linear trim `20.01`..`20.07` (plinth `20.02`, hanging rail `20.06`, filler
`20.07`); fittings `50.*`. Construction recipes and honest capability limits are the topic ids:
`construction.carcass`, `construction.shelves`, `construction.fronts`, `construction.drawers`,
`construction.mezzanines`, `construction.plinth`, `construction.rails`,
`construction.back-panels`, `construction.materials`, `construction.hardware`,
`construction.joins`, `construction.gaps-and-standards`, `capabilities.status`.

A labelled drawer without its full part set is missing, not a shelf gap; an opening with no child
is free space; an unmatched label is `UNKNOWN` -> ask.

## 2. Uncertainty and contradiction ledger

Record each fact as `{value,status,source,evidence}`. Structural `UNKNOWN` is blocking: size, unit,
bay count, section bounds, door type, sliding system, gap rule, missing part. Non-blocking
`ASSUMED` values come from catalogue/scene settings with a reason, for confirmation. Material,
thickness and gaps come from catalogue, sheet or workshop standards, never invented; read topic
`construction.gaps-and-standards`.

## 3. Geometry planning

Write one dimensions table and one parts table (row: id, role, class, parent/group, material,
thickness, `x/y/z` min and size, stance, status) using `calculate`. Derive coordinates once; never
retype numbers. The geometry conventions live in `semantics.drawing` and `geometry.panels`; for an
irregular void read `geometry.niche-fill`.

## Furniture Blueprint schema

Synthetic example (illustrative only; replace every number with confirmed facts):

```json
{
  "schema": "z3l.furniture-blueprint/1", "units": "mm",
  "products": [{"id":"P1","name":"wardrobe","class":"10.01.03",
    "envelope":{"x":1200,"y":600,"z":2000,"status":"CONFIRMED"},
    "construction":{"door_type":"hinged","gaps":[],"two_sided":false,"status":"CONFIRMED"}}],
  "sections": [{"id":"S1","product":"P1","x0":0,"x1":520,"status":"CONFIRMED"}],
  "spaces": [{"id":"A1","section":"S1","kind":"mezzanine","z0":1700,"z1":2000,
    "bottom_part":"p-mez-bottom","top_part":"p-roof","status":"CONFIRMED"}],
  "components": [{"id":"D1","kind":"drawer","space":"S1-lower","class":"10.30","front_class":"10.26",
    "parts":["p-d1-front","p-d1-side-l","p-d1-side-r","p-d1-bottom","p-d1-back"],
    "height_mm":180,"status":"INFERRED","blockers":["confirm drawer construction"]}],
  "dimensions": [
    {"id":"D1","value":1200,"unit":"mm","measures":"overall width","view":"front","status":"CONFIRMED","evidence":"top chain"},
    {"id":"D2","value":8,"unit":"mm","measures":"unresolved remainder","status":"UNKNOWN","evidence":"1200-1192"}],
  "parts": [{"id":"p-left","role":"upright","class":"10.10","product":"P1","group":"carcass",
    "material":"board","thickness_mm":18,"length_mm":1950,"width_mm":580,"at_mm":[0,0,0],
    "stance":"post","edge_band":[],"status":"CONFIRMED"}],
  "checks": [{"name":"width_chain","expression":"520+600+4*18","result":1192,"expected":1200,"ok":false,"status":"UNKNOWN"}],
  "assumptions": [{"id":"S1","value":"...","text":"...","requires_confirm":true}],
  "questions": [{"id":"Q1","blocking":true,"text":"What occupies the remaining 8 mm?"}],
  "next": "furniture-validation"
}
```

## Pre-build gate

Pass only if every check in topic `verification.pre-build` passes; validate the JSON with
`blueprint_check` before building, including sheet and cut-list feasibility against the material's
catalogue sheet (an oversized part and a cut list that exceeds stock fail with `SHEET_FIT` naming
the part and the sheet). Else stop and present gaps and questions.

## After building

Run `blueprint_verify` against the Blueprint and the current scene after the build batch and before
claiming the build done. A missing, extra or misplaced part or a sheet-fit issue fails even with an
empty `inspect`; only a passing `blueprint_verify` (`verdict: PASS`) permits `READY`. Never declare
a build done without it.
