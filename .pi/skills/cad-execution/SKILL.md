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

**First step every turn:** call `command_list` and read `mode` and `mode_note`. The person owns the
Plan/Build switch (Ctrl+J). Mode and batch rules are topic `capabilities.status`: in `plan` never
call `command_batch`, `undo` or any mutating command; present a plan and ask to switch to Build.
Re-check mode only when the panel says it changed.

## Pipeline

Topics `capabilities.recipes` and `semantics.status-ledger` own the stages, loop caps and honesty
limits; use the matching skills for their procedure:

1. `image-brief` — attached images into the Observation Sheet.
2. `furniture-blueprint` — the mandatory Blueprint before any CAD command.
3. `furniture-validation` — pre-build gate (`verification.pre-build`).
4. Construct in Build mode following the construction topic ids (start with `construction.carcass`
   and `capabilities.status`; read `geometry.panels` for panels, `geometry.niche-fill` for voids).
5. `furniture-validation` — post-build check (`verification.post-build`): `query`, `inspect`,
   `blueprint_verify`, then `render_preview` when a device exists.
6. Report honestly: name what was built, what is `PARTIAL`/`BLOCKED`, and every limitation.

## Execution rules

- Read a command schema with `command_list` (`command: "<id>"`) before first use; never guess a key
  or unit. Units and stances are in `guide` (`units`, `placements`, `stances`); use `calculate` for
  every dimension, sum, angle, area or conversion.
- One `command_batch` per coherent unit; name created nodes with `as` and refer with
  `{"$ref":"<name>"}`. Never edit the scene file, invent ids, commands or classes.
- A refusal is not progress: read the sentence naming the field or unit, fix and retry once in the
  same turn; if it repeats, stop and report/ask. Never report success from a clean `inspect` or a
  partial build.
