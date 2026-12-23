---
name: cad-execution
description: "Run the staged furniture pipeline in Z3L: check chat mode first, execute commands in safe batches with real schemas and units, verify actual results, cap loops and never claim success early. Use for any furniture build or edit in Plan or Build mode."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: cad-execution
---

# Execute the furniture pipeline safely

**First step every turn:** call `command_list` and read `mode` and `mode_note`. The person owns
the Plan/Build switch (Ctrl+J). If `mode` is `plan`: never call `command_batch`, `undo` or any
mutating command; use reads/view actions only, present the plan and ask to switch to Build. Never
say "done"/"built" in Plan mode. Re-check mode only when the panel says it changed.

## Mandatory pipeline

| Stage | Input | Output | Skill | Pass condition | Stop/error |
|---|---|---|---|---|---|
| 1 Understand | images | Observation Sheet | `image-brief` | layers/views/dims labelled | ask blocking question once |
| 2 Blueprint | observation/request | Furniture Blueprint | `furniture-blueprint` | chains close, parts complete | stop, list gaps, ask |
| 3 Pre-build | Blueprint | checklist result | `furniture-validation` | 12 checks pass | fix table or ask; no CAD |
| 4 Construct | passed Blueprint | batches | `cad-execution` | every batch succeeds | read refusal, fix, max 1 retry |
| 5 Post-build | document | query/inspect report | `furniture-validation` | counts/coords/findings match | fix cause once per cycle |
| 6 Visual | scene + images | report/limitation | `furniture-validation` | picture available & matches | state limitation or fix |
| 7 Report | evidence | honest result | `cad-execution` | only PASS/READY claimed | list gaps/unknowns |

## Construction rules

- Read a command schema with `command_list` (`command: "<id>"`) before first use in this
  conversation; never guess a key/unit. Placement translation and `panel.create.standard.at` are
  mm; `Length` fields are micrometres; rotation is `[x,y,z,w]`, identity `[0,0,0,1]`;
  `panel.create` nominal size is length/width only, thickness from material. Use `calculate` for
  every dimension, sum, angle, area or conversion.
- Create/open the product frame first (`product.create` or the open product id from the scene
  brief), then parts inside it; order: frame -> panels/assemblies -> banding/trims ->
  machining/connections/catalogue items. One `command_batch` per coherent unit: name created
  nodes with `as`, refer with `{"$ref":"<name>"}`. Never edit the scene file, invent ids or use a
  non-existent command/class.
- If `command_batch` is refused, read the sentence naming the field/unit, fix and retry once in
the same turn; if it repeats, stop and report/ask. A refusal is not progress.
- After every batch call `query` (`tree`, `nodes`, `parts`, `bounds`, `diagnostics`) and
  `inspect`; compare with the Blueprint before speaking.

## Loop and honesty limits

- At most 2 interpretation passes per ambiguous element; then record `UNKNOWN` and ask.
- At most 1 recalculation of a coordinate chain unless a `CONFIRMED` input changed.
- At most 1 retry per refused command and 3 check-fix cycles per task; then return `BLOCKED`
  with failed check rows, missing parts and open questions.
- Never report success from a clean `inspect`, a successful tool call or a partial build; success
requires post-build numeric checks and (when available) visual check. Otherwise say `PARTIAL`
and list missing/unverified/omitted items.
- If a fitting/component has no creation command or catalogue model, record the limitation and
  ask; never substitute a panel or geometry body silently.
