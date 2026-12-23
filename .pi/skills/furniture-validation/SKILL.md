---
name: furniture-validation
description: "Verify the Blueprint before building and the actual Z3L document after building: completeness, query/inspect evidence, coordinate comparison and visual reverse check. Never treat a clean inspector as proof the piece matches the drawing."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: furniture-validation
---

# Validate completeness and the real result

`inspect` proves only Z3L rules: `envelope_out`, `body_overlap`, `shelf_fit`, `rail_place`,
`edge_band`, `door_gap`, `sheet_fit`, `fasten_fit`, `connection_lost`, `connection_stack`,
`connection_patch`, `coplanar_faces`, `import_leftover`; `query diagnostics` proves only panel
issues. Zero findings do not prove the drawing was built: missing drawers, mezzanine bottom,
invented filler or filled void are usually legal geometry.

## A. Pre-build gate (before first CAD command)

All must pass, else stop and ask:

1. Overall width/depth/height equal confirmed sheet values; unit stated.
2. Width chain closes: sections + uprights/trims = overall width (<=0.5 mm).
3. Height chain closes: base/plinth + openings + horizontal thicknesses = overall height.
4. Every space has top/bottom bounds; every shelf has coordinates and clear opening.
5. Every drawer has the complete part set from `furniture-components`.
6. Every mezzanine has its own bottom and top/roof, not a substituted shelf.
7. No part in a free opening unless confirmed; no unapproved filler/dobor.
8. No overlapping parts and no unexplained gaps.
9. Every part has confirmed material/thickness or a labelled non-structural assumption.
10. Every blocking `UNKNOWN` is answered; contradictions not silently repaired.
11. Part/component counts match Blueprint and sheet.
12. All arithmetic computed once with `calculate` and stored in one table.

## B. Post-build document check (after every batch)

1. `query` `tree` and `nodes`: confirm product/open product, node count, names, classes, groups.
2. `query` `parts`: compare with Blueprint - missing, extra, duplicate, wrong class, material,
   thickness, length/width/height or position.
3. `query` `node` (`full`) or `bounds` for critical parts; compare coordinates.
4. `query` `diagnostics` and `inspect`; classify each finding error/warning/info.
5. Check assemblies: each drawer has front+2 sides+bottom+back; each mezzanine has own bottom and
   top; each opening is empty or intentionally filled.
6. Record check, expected, actual, delta, verdict `PASS|FAIL|UNKNOWN` (tolerance 0.5 mm;
   missing/extra part is `FAIL`).

Fix each named cause once in a new batch (or ask), then re-query; at most 3 check-fix cycles, then
stop and report exact failed rows. Never repeat a batch that already ran; never claim success
while a check is `FAIL`/`UNKNOWN`.

## C. Visual reverse comparison

If a picture tool is available (MCP `render_preview`; the chat wire may not yet expose it), render
the scene and compare by region with source images: extra/missing panels or drawers, wrong shelf
heights, missing mezzanine bottoms, filled voids, wrong front gaps; record region/severity. If
unavailable, state `visual_check: UNAVAILABLE`; never claim visual verification.

## Verdict

Return `checks_passed/total`, `findings` (code + node ids), `missing`, `extra`,
`coordinate_deltas`, `visual_check` (`PASS|FAIL|UNAVAILABLE`), `verdict`
(`READY|PARTIAL|BLOCKED`). `READY` only when pre-build gate passed, post-build checks pass, no
errors remain, and the answer names built vs unknown/omitted.
