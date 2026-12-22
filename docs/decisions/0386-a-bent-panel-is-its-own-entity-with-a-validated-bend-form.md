# 0386. A bent panel is its own entity with a validated bend form

- Status: Superseded by 0390
- Date: 2026-12-21

## Context

ADR 0346 made a bend an optional `PanelBend` field and `panel.bend.set` / `panel.bend.clear`
commands on the ordinary straight panel, with a Bend section in the straight panel card. The owner
asked for the K3-Mebel model instead: a bent panel is its own panel entity with its own furnType
(class `10.16` bent-panel), created as a bent panel and edited through its own form, never by a
bend switch on a straight panel (`cargo xtask k3 "Гнутые панели"`, `"Параметры (закладка параметров
мебельной панели)"`, `"Мебельные панели"`, and the macro pages `Задание формы панели` /
`Прочитать форму панели`). The schema before this change was 60.

## Decision

- **Separate node kind and class.** `Node::BentPanel(BentPanel)` is a leaf beside `Node::Panel`. A
  bent panel is born with semantic class `10.16` bent-panel, counted once by the order package as a
  shop-made part; a straight panel has no bend field, no bend getter and no bend command. The old
  straight-panel `bend` field is gone; a file carrying it is refused by name, and the pre-1.0 rule
  bumps the scene schema to 61 with no migration or alias.
- **Validated record.** `BentForm` is tagged by `kind` and stores K3's two constructions: `Wall {
  leg_a (L1), leg_b (L2), angle (A), radius (R), width (W), symmetric, axis, concave }` and `Arc {
  chord (C), sagitta (H), width (W), shift (T), axis, concave }`. Width is the straight dimension
  along the bend axis; the developed length and the nominal flat size derive from the form. Hostile
  legs, width, radius, angle, chord, sagitta or shift are refused by named `BendError`s before an
  id, a revision or an outline is touched; a symmetric wall requires equal legs.
- **Developed body.** `BentPanel` wraps a straight `Panel` holding the flat developed board, so
  thickness, material, faces/edges, banding, cutouts, machining and order counts stay panel facts.
  `BentForm::nominal_size()` maps the bend axis to the panel frame: along `Y` the developed length
  is X, along `X` it is Y (width W on X). A form edit validates the new developed geometry against
  the stored machining and updates the inner panel's size in one revision.
- **Geometry.** The finished flat body and bands are built and tessellated as before, then
  `param::deform_bent_mesh` clips triangles at stations along the developed direction and maps them
  onto the form's straight-arc-straight or chord-sagitta mid-surface path, rotating normals and
  carrying the thickness; the shift T moves the slab along its thickness axis. The mesh cache keys
  the form record, so changing the radius, angle, chord, sagitta or form rebuilds only that panel.
  Bent panel-type plinths are built as `BentPanel` entities and decoded back to their run through
  the same form.
- **Commands and card.** `panel.bent.create` (parent, name, material, form, placement) creates the
  entity in one revision and one undo entry; `panel.bent.set` (panel, form) replaces its form in
  one revision and one undo entry. `panel.bend.set` and `panel.bend.clear` are removed. The
  Furniture Panels group gains a live `furniture.panels.bent` cell with `scene/bent` artwork, an
  inventory row with Ribbon and Palette places, and the palette builds the same default bent wall.
  The bent panel card draws only the form choice and the fields of that form, in one label column
  with live scrub fields; the straight panel card keeps no bend section.
- **Plinth.** A bent panel-type plinth uses a `BentPanel` node with a Wall form; `run_of_bent_panel`
  decodes its placement and form back to the run.

## Consequences

- Every reader that treats panel material, banding or machining answers the developed body for both
  panel entities; shape commands that rewrite the developed size guard the bent entity
  (`BentPanelSizeDerived`).
- A bent panel's geometry is still a mesh-level deformation of the flat developed body; a kernel
  boolean that needs the curved solid would have to read or extend the port.
- Derived drilling holes remain flat-panel holes and do not follow the bend yet.
- Scene schema 61 refuses schema 60 and older files by number, and a straight panel with the old
  `bend` field is refused by name; the golden scene and recipe fixtures are regenerated at 61.
