# Materials and catalogue

Status: pointer. The catalogue outgrew this document: it is the workshop's catalogue of nomenclature —
items, kinds, properties, families, packages, part documents, suppliers' prices and the rules that pick
and place them (ADR 0148).

The specification lives in:

- [Nomenclature catalogue](nomenclature.md) — items, kinds, properties, families, render material and finish,
  part documents, packages, prices, revision and storage;
- [Processing and rules](technology.md) — machining, tools, placement rules and derived holes.

The two typed tables this document used to describe — `PanelMaterial` and `EdgeBandingMaterial` in
`crates/model/src/catalog.rs` — the `MaterialId` type and the mock catalogue file are temporary. They
are deleted by the change that lands the catalogue (ADR 0096: before the first release the format has
no past). The rules that survive the change and apply to a sheet material and to an edge banding are
those of the catalogue: a stable id that is never reused, lengths as integer micrometres, prices as
whole minor units with a declared currency, a missing record is a diagnostic and never a substitution,
and the catalogue is not part of the scene file.

The render material library and its window have a design record of their own:
[`docs/design/render-assets.md`](../design/render-assets.md) — typed Surface/Light assets, the asset
editor layout, parameter audit and preview controls (ADR 0319); and
[`docs/design/emboss.md`](../design/emboss.md) — procedural emboss generation (ADR 0320).

The library's operations have one shared layer, `materials::Workshop` (`crates/materials/src/ops.rs`):
the material window, `z3l materials` and the MCP `materials` tool all open the catalog, validate the
whole library, keep the byte-for-byte backup, log the write and answer the same JSON report. The
assistant never edits `library.json`, `libraries.json` or `textures/` directly; its workflows are in
`.pi/skills/material-authoring/SKILL.md` and `.pi/skills/material-library/SKILL.md` (J34, ADR 0323).
After `materials` creates or edits a record, the agent reveals it itself: the flat MCP action
`ui_action show_material` takes optional `id` or exact `name` and optional `materials_tab`
(`materials`/`textures`/`procedural`), opens the Materials window, unfolds the library and folders,
selects and highlights the row, and reports `materials` state (`open`, `tab`, `selected`,
`visible_rows`) through `ui_inspect` (J43, U244). Old actions keep their shapes under
`deny_unknown_fields`, and the system prompt and tool descriptions teach the agent not to ask the
person to click a material row.

A material window record can also be assigned directly to the active scene: its **Assign to object**
action hides the window, shows a compact viewport pick hint and lets the next panel or object click
write one `node.material.set` for the selected material record, selecting the node and naming it in
the window status on return; Escape or Cancel returns without writing. Panels and objects accept the
assignment, a catalogue instance is refused with the sentence that it wears its model's materials,
and a dirty or unsaved draft cannot arm (U229).
