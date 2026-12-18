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
