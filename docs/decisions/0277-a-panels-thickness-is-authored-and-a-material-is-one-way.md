# 0277. A panel's thickness is authored, and a material is one of its two ways

- Status: Accepted; retires the `NoMaterial` diagnostic of 0008 and amends the legacy-load clause of
  0006
- Date: 2026-12-04 (owner), refined 2026-12-11
- Governs `crates/model/src/panel`, `crates/model/src/properties.rs`,
  `crates/model/src/project/panel_cmds.rs`, `crates/engine/src/panel_cmds/panel.rs`,
  `crates/ui/src/panel_card.rs`, `crates/export/src/rows.rs`, `app/src/document.rs`

## Context

A panel's third side came from its catalogue material: `panel.create` named a record, the record named
a thickness, and `last_known_thickness` was only the fallback a file carried for a material the
directory had lost (0006). A workshop knows the thickness before it knows the decor, and a project
converted from another program names a number and nothing else — so O36 added a set of impersonal
plain boards by thickness, which made a board possible but made every imported board wear a record it
never had. The owner settled the question on 2026-12-04 and added the name on 2026-12-11: the board's
number is authored directly, and a catalogue record is one of two ways to author it, never a second
number stored beside it.

## Decision

**A panel carries one truth about its third side: a record's thickness, or its own.**

- **The document does not change shape.** `Panel.material` is already an `Option<ItemId>` and
  `last_known_thickness` is stored beside it; a panel with no material is a legal panel and its stored
  number is the board. No schema version moves and no migration is written (0096).
- **`panel.thickness.set { panel, thickness, name }`** writes the number, validates it against the
  board's two ends (one micrometre to one metre), clears the material and writes the name in one
  revision — one command, one undo entry, and no state in which a panel carries a record and a
  number that disagree. `panel.material.set` keeps its meaning — name the record, take its thickness
  — and clears the name.
- **The name is a property.** The maker's own name for the board is stored as the `material.name`
  text property (`SYSTEM_MATERIAL_NAME`), trimmed, an empty one removing it. It travels with the node
  and needs no file field; the generic properties card hides the key, because the material section is
  its one editor.
- **The card is the mode.** The «Материал | Толщина» switch in the panel card reads its position from
  the document — a panel with a record opens on «Материал», a board by thickness on «Толщина» — and
  flipping it writes nothing. On «Материал» the record row takes input and the name and number are
  read out of it; on «Толщина» the name and number are fields and the record row is **not drawn at
  all**, because there is no record to name (owner, 2026-12-11). Both sides therefore draw one width
  and switching moves no edge.
- **A panel with no material is not a defect.** `PanelDiagnostic::NoMaterial` and its `no_material`
  code leave the published list; a record the catalogue lost is still `MissingMaterial`, and the
  status bar warns about that alone.
- **The order package reports an unpriced part as unpriced.** A part with no record has an empty
  `material_id`, no `materials` row and no `sheets` row, so its zero price claims nothing; and an
  appended `parts.material` text column prints the board's name — the record's, the maker's, or
  `Plain <n> mm board` when it has neither, the one fallback the card no longer draws — because
  `material_id` is the directory's id by contract (0095).
- **The K3 import authors by thickness.** It creates the panel through the plain board
  `panel.create` must name and then dispatches `panel.thickness.set` with the file's exact number and
  no name, in the same planned edit. A thickness no plain board carries stays the panel's own number
  instead of the nearest row's.

## Consequences

- A board can be drawn, measured and cut before its decor is chosen; asking a shop "which board" no
  longer forces a catalogue record that pretends to be one.
- A panel without a material cannot be priced: its sheet, its stock and its price have no source
  until a record is named.
- O36's plain boards stay useful as the record a plain panel tool creates and as the door the import
  must pass through; they are no longer what an imported board ends up naming.
- The two modes are two commands, so the assistant, the palette and the card reach the same write.
