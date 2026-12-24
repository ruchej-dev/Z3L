# Blueprint feasibility gate (J57)

Status: implemented in `stream/agent`; programmatic gate, no model or network needed.

## Incident measured

The 2026-12-24 in-app wardrobe build passed `blueprint_check` with a 2864 x 600 mm bottom against a
2800 x 2070 mm sheet; only `inspect`'s `sheet_fit` found it after the build. `blueprint_verify` was
never called in the build turn, and schema mistakes (`parts_meta` as an unknown field, a missing
`status`) surfaced only as raw serde parse errors inside the build loop.

## Gate

- **One sheet rule.** `engine::inspect::part_fits_sheet` is the single size/turn rule used by both
  `inspect::sheet_fit` and the Blueprint gate; `engine::inspect::material_sheet` resolves a
  Blueprint material name or catalogue id to its catalogue board sheet and, when a stock overlay is
  present, the sheet count on hand.
- **Before build.** `blueprint_check` and `blueprint_verify` validate schema, named statuses and
  feasibility through `validate_blueprint_for_session`: every stated part must fit its sheet in one
  of the two saw turns, and a cut list whose material has a stock overlay must fit the available
  sheets. Failures are `SHEET_FIT` issues naming the part(s) and the sheet; the document is never
  touched.
- **Readable schema failures.** Bad Blueprint or request JSON returns `SCHEMA_INVALID` with the
  field path and field name (for example `blueprint.parts[0].status` for a missing `status`, or
  `blueprint.parts_meta` for an unknown key) instead of a bare parser sentence.
- **No unverified completion.** In one chat turn, a landed build batch (`panel.*`, `product.*`,
  `object.*`, `profile.*`, `plinth.*`, `array.*`, `boolean.*`, `node.delete`/`duplicate`/placement/
  reparent, `catalogue.insert`) marks the scene unverified; a later passing `blueprint_verify`
  clears the mark and a later build change clears it again. A closing answer that claims completion
  while unverified is withheld and answered with a Note naming `blueprint_verify`; the existing J54
  reply/tool/idle caps bound the loop, with no second cap.
- **Skills and prompt.** `furniture-blueprint`, `furniture-validation`, the knowledge topic
  `verification.post-build` and the system prompt tell the model to call `blueprint_verify` after
  the build and before claiming done/`READY`.

## Golden tests (2026-12-24 numbers)

- `parts[0]` 2864 x 600 mm on 2800 x 2070 mm fails `SHEET_FIT` with the part id and sheet named.
- Split parts 1120 x 600, 592 x 600 and 1120 x 600 pass the same gate and the
  `sheet_fit_split_bottom_fits` benchmark fixture.
- A material naming a catalogue board reads that board's sheet even when the profile fallback sheet
  is larger.
- Scripted chat tests prove a build turn cannot deliver a `READY`/done claim without a passing
  `blueprint_verify`, a passing verify releases the claim, and a later build invalidates it.
