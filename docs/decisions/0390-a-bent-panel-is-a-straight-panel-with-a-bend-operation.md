# 0390. A bent panel is a straight panel with a bend operation, constructed by ends

- Status: Accepted
- Date: 2026-12-21
- Supersedes: 0386

## Context

U218 (ADR 0386) made a bent panel its own node entity `Node::BentPanel`, born whole with a
`BentForm` and a card that showed only that form. The owner rejected that shape: a bent panel is a
built straight panel with a bend operation applied to its body, and it must keep the full panel
functionality the bent shape allows — construction ways, the whole panel card, edges and banding
including on bent edges, cutouts and machining, material, properties and the order package. The
bend itself must be a geometric operation on a panel body, not a separate object created finished
(U220, 2026-12-21).

K3-Mebel's prior art was studied for behaviour only: «Гнутые панели» (bent wall by start, two
directions, radius and height; wall arc by start, height, opposite end and sagitta), «Параметры
(закладка параметров мебельной панели)» (both forms' numbers, Symmetry, Concave, bend axis OX/OY),
and «Привязки» (the wall arc built by pointing the ends of facade panels and typing the sagitta).
No wording, artwork or data from it is copied.

## Decision

- **One panel entity and an optional bend operation.** `Node::BentPanel` and `BentPanel` are gone.
  `Panel` carries `bend: Option<BentForm>` beside its outline, material, banding and machining, and
  serializes it as `bend` (schema 62, bumped without a migration per ADR 0096). `BentForm` keeps
  K3's two validated constructions — `Wall { leg_a, leg_b, angle, radius, width, symmetric, axis,
  concave }` and `Arc { chord, sagitta, width, shift, axis, concave }` — and `BentForm::fitted` builds
  a form that develops to the panel's existing size exactly, so applying a bend to a built contour
  or rectangle board does not silently resize it unless the maker edits the form.
- **Commands and data flow.** `panel.bend.set` (panel, form) applies or replaces the operation in
  one revision and one undo entry; `panel.bend.clear` (panel) removes it and leaves the developed
  straight board. Both validate the form and the resulting geometry against the stored banding and
  machining before writing; a contour panel refuses a form whose developed size differs from its
  ring bounds (`PanelError::BendResizesContour`), and a stored bend whose size disagrees with the
  panel is refused by name on load. `panel.create` gains an optional `bend` field so a construction
  gesture writes the straight board and its bend operation in one command and one undo entry; the
  class becomes `10.16` bent-panel on apply and is cleared with the bend.
- **Improved construction by ends.** The `furniture.panels.bent` ribbon cell arms a fourth
  by-points method, *By ends*: four snapped points — start corner, height point at that end,
  opposite end on the chord, and a bulge point — define the width, chord, sagitta and bulge side in
  one gesture (`bent_board_from_ends`), then `panel.create` builds the board and applies the chord
  arc bend. This replaces K3's six-step wall and four-point arc entry with four snapped points and
  no work plane chosen in advance; the card's Bend section then edits either K3 form and its
  numbers.
- **Full panel card and features.** The ordinary panel card is the one card for a bent panel, with
  all of its families — material, shape, banding, machining, fasteners, properties, diagnostics —
  and a Bend section in Dimensions offering Flat / Bent wall / Wall arc with the form's live
  fields. Dimensions shows the developed size read-only with its hint. Banding, cutouts, bevels,
  profiles and machining stay the panel's own records in the developed frame, and the mesh stage
  deforms the finished flat body and every band together; derived holes still follow the flat body
  for now. Bent plinths are stored as bent `Panel`s through the same form.
- **Interface surface (amended by U223).** The flat panel card carries no make-bent conversion:
  the Bend section appears only on a panel that already has a bend, where its fields edit the form
  and Flat removes it; bending a flat board is the standalone `furniture.panels.bent` tool.
  `panel.create` with a bend always ends in class `10.16` bent-panel even if another class was
  passed beside the form, and the card folds secondary section groups at the bottom. The original
  interface rows remain: `panel.bend.set` and `panel.bend.clear` are Card and Palette rows;
  `furniture.panels.bent` carries the existing `scene/bent` artwork; `panel.bent.create` and
  `panel.bent.set` retire.

## Consequences

- One panel entity carries every panel feature; a bent panel is not a special kind of node and its
  operations, selection, move, rotate, duplicate and delete are the panel's own.
- A rectangle panel's developed size follows an edited form, as K3's panel type does; a contour
  panel keeps its ring bounds and accepts only a form that develops to them.
- Geometry remains a mesh-level deformation of the flat developed body: a kernel boolean that needs
  the curved solid would have to read or extend the port.
- A scene file from schema 61 or older no longer opens; the golden scene and recipe fixtures are
  regenerated at schema 62.
