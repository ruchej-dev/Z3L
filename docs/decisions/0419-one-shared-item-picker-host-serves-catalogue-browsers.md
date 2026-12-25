# 0419. One shared item picker host serves every catalogue browser

- Status: Accepted; carries forward the browser of [0297](0297-a-material-is-chosen-in-a-browser-window-and-one-kinds-records-are-the-first-list.md) and settles the owner's answer Q4 for U256
- Date: 2026-12-25

## Context

ADR 0297 made the panel's material a browser over the catalogue: one `egui::Area` on
`Order::Middle`, over the scene, with its rectangle handed to `Chrome::covers`; its module
`material_picker.rs` built the window and owned the `HOST_OWNERS` row. Edge banding, fasteners and
cutters still fall back to flat combo boxes without search, families or preview, and copying that
window per record kind would create several opaque `Middle` hosts with their own focus, Escape and
chrome contracts.

## Decision

**`crates/ui/src/item_picker.rs` is the one configurable popup host for choosing a catalogue
record, and each record kind is a `PickerSource` configuration.**

- The host owns the single `egui::Area(Order::Middle)` construction, the window bounds, the optional
  family column, the search field, the list rows, the preview column, the Escape reset-then-close
  and Enter-takes-preview-or-first-row behavior. Its open state, query, family, preview and last
  rectangle stay view state of the card that owns the picker, never document data.
- A configuration (`PickerSource`) supplies localized words, a family list (catalogue kind, tool
  class or empty), the rows left by family and search text, a property predicate hook and the preview
  facts of the highlighted record. `MaterialPicker` becomes the `BoardSource` configuration over
  `BoardView`; `BandingSource`, `ToolSource` and `FastenerSource` configure `BandingView`,
  `ToolView` and the fastener `NomenclatureItem` on the same host.
- `xtask/src/ui_rules.rs` moves the single `HOST_OWNERS` row from `material_picker.rs` to
  `item_picker.rs`, which owns the shared picker popup. A second module may not construct another
  catalogue picker host; a new record kind adds a configuration and keeps the same `Middle` chrome
  contract (ADR 0080, ADR 0292, ADR 0297).

## Consequences

- The panel material picker keeps its pixels, commands and undo entry; its tests stay in
  `material_picker.rs` over the same board configuration.
- U257-U260 extend the board, banding, fastener and cutter configurations without adding a host.
- The UI host contract changes ownership from `material_picker.rs` to `item_picker.rs`, so this ADR
  records it and the `ui-rules` table names the shared module.
