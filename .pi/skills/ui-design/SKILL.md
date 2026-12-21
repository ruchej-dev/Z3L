---
name: ui-design
description: "Design, audit and review Z3L's interface: a panel, card, form, dialog, toolbar cell, ribbon, popover, context menu, tool card, palette, icon, colour, spacing, wording, cursor, drag or keyboard behaviour. Use before and after adding or changing any panel, form, button, field, menu or shortcut under crates/ui or the app chrome in app/src, and when judging whether a screen works for a furniture maker."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: ui-design
---

# Design the Z3L interface

The user is a furniture maker, not a designer: they measure panels, fit hardware and drill holes.
The interface must feel like a native professional tool — dense, quiet, predictable — and it must
never make the person think about the program instead of the cabinet. This skill is the procedure
and the rubric for that; it is not a style essay and it does not replace an ADR.

## The bar is not a specification

"Make it like Blender" names a **quality bar**, never a design. The model knows a general idea of a
professional 3D editor and nothing about our decisions — which button, which modifier, what the
drag threshold is, what a grip means here. Any borrowed behaviour is decomposed before it is used:

```text
intent / input / feedback / recovery / edge
```

Four or five of these become our decision, written in our words, and recorded in an ADR when it is
not reversible. "As in X" on its own is refused: it is a guess wearing a citation.

## Procedures this one calls
This skill owns the brief, the rubric and the invariants. Three parts of the work have their own
procedure, and the brief names which one it needs:

- **Where the capability lives** — `place-capability` for an id or place added, renamed or removed:
  the inventory row, places, context, key, icon and atoms (ADR 0117, 0118); an action without a row
  is improvised.
- **How the operation behaves** — `design-operation` for a gesture or mode: state machine, preview,
  typed number, cancel, one undo entry, feedback budget, cursor; it fills the same five-line form.
- **What the drawing says** — `drafting` for a dimension, view, section, drawing surface or icon:
  the GOST/ISO grammar, six dimension types and icon rules; a drawing icon invents no order.

Each ends at a gate command; a change that needs none of them is a layout or a wording change.

## Audit is part of the work, before and after

This audit is not left to a review someone runs at the end. Before the first edit of any new panel,
card, form, dialog, popup, button, field, ribbon cell, menu row (a context-menu row above all),
palette row or shortcut, run the **pre-flight audit** in `references/audit.md`: inventory the
existing controls, name the subject and context, write the engineer's access path, the control and
form logic and the context-menu admission table. After the last edit, run the **post-flight audit**:
diff walk, rubric with evidence, a **visual layout pass over rendered pixels** (native-size crops,
measured gaps, label and number alignment, filled stages, no dead gutters, toggles before/after,
every new control pressed), worst case in every state, context-menu set, search and verification
actually used. Both live in the task note; a UI change whose audits are unanswered is not done.
`/ui-review` runs the same form over a diff on demand.

## Sources of truth
Read the row and only the row you need; never re-derive a rule that is already written.

| What | Where |
|---|---|
| The rules of this project | `AGENTS.md` §4.1 (commands), §4.10 (space and views), §4.11 (assistant), §4.12 (icons) |
| The product and its vocabulary | `PROJECT.md`, `docs/domain/*.md` |
| Where a feature lives | `plan/map.md` (feature → file + anchor) |
| Tokens, palettes, metrics | `crates/ui/src/theme.rs` (`Palette`, `Ramp`, `ThemePreset`, `STEP`, `RADIUS`, `RIBBON_*`, `HEADER_*`, `STATUS_HEIGHT`, `contrast_ratio`) |
| Icon meaning and format | `assets/icons/STYLE_GUIDE.md`, `assets/README.md` |
| A user-facing word | `crates/text/src/messages.rs` (ADR 0086) |
| Why an earlier decision was made | `docs/decisions/`, one short file per decision |

When a document and the code disagree, the code is the evidence and the document is the defect:
fix the document in the same change (AGENTS §1, "if the hint is wrong, fix the hint").

## Invariants that are not a matter of taste
- Every document change is a command dispatched by id; the UI never writes a placement, a panel or
  a property (AGENTS §4.1, §4.10). A new surface that needs a mutation needs a command first; a new kind of object ships with its creation control — ribbon cell, creation gesture or card button — not only an API row (AGENTS §1.3).
- `ui` does not see `wgpu`; the shell wires the renderer. State that is not document data — camera,
  selection, hover, armed tool, open containers, layout — lives in the session or the shell (§4.10).
- Colours, radii, heights and gaps come from `theme.rs`; a literal colour in a feature module is a
  defect (ADR 0063, 0089), and `cargo xtask ui-rules` fails it. Hover, press, disabled and hairline
  states are mixed from the palette, never hand-picked.
- Numbers are typed through the one scrubbing field (`crates/ui/src/scrub.rs`, ADR 0092), with the
  unit outside the box; a bespoke drag arithmetic is a second field, and we have one.
- **A state switch changes controls in place**: one row per fact, the same rows in the same order on
  both sides of a mode, so neither the width nor the height of the surface moves when it flips. No
  row exceeds its column; user strings truncate or wrap, never widen the layout. A toggle never
  moves a sibling column: one measured label column aligned to one edge, right-aligned numbers,
  the theme gap between buttons and between label and field, one row for controls that fit one row,
  visible segmented choices instead of a cycling button. No stage floats in a dead gutter; empty
  space is owned by a preview, an explanation or a panel spanning the column. Every field must be
  explainable to a maker: a magic number becomes a labelled visual picker, preset or removed. Every
  `?` help button and icon action answers a click visibly, and a picture change refreshes its chip.
- Every user-facing string is a message with a stable id (`crates/text`), not a literal: a missing
  translation must be a compile error, not an English word in a Russian screen.
- A floating surface is an `egui::Area` on `Order::Middle` over the scene, declared to `Chrome::covers`,
  so a click is chrome, not a pick, a border drag or a camera gesture (ADR 0080), and one row of
  `HOST_OWNERS` in `xtask/src/ui_rules.rs`; a custom pointer and its guides stay in the scene, under
  the chrome, while every panel, widget, field and border keeps the system icon (ADR 0122, 0123).
- Long work previews; it does not block. A changeable value fills `Session::preview` and one
  confirmed action commits it (ADR 0093).
- Nothing is available only by hovering, and nothing destructive is confirmed by a dialog when undo
  would do.
- **A resizable window's content never asks for available width or height as its minimum.** egui windows
  follow their content (`desired_size.max(last_content_size)`), so available-plus-siblings, a stroke or a
  reserve ratchets them (X108, X131, X164): measure from constants, let a bounded `ScrollArea` take the
  rest, check each column's `min_rect` in both languages, truncate it and run the resize test + live sweep.
- A context menu is the grammar of the object under the pointer, not a menu of the program: only
  subject-owned entries an engineer expects there, related rows in one section, destructive last,
  disabled with a reason (ADR 0115, 0117). Filler, document-wide and view commands, inline text
  entry and batch-only actions stay out; a menu that needs scrolling is a finding.

## The product in one screen

- Nodes: a container (component when it carries a furniture type), a panel with an outline and
  machining, a drawn path, a body grown from a path, a parametric primitive, a camera, a light.
- Every node has an origin, a pivot, a placement and a typed property bag; a panel keeps its frame
  at the minimum corner, faces `A`/`B`, vertices and edges with stable ids (ADR 0083).
- Two manipulation modes: move and rotate, both acting at `pivot_local` (ADR 0026, 0088).
- Creation is armed, not modal: a tool arms, the next work-plane click creates, Esc disarms,
  a preview shows the result before the commit.
- Surfaces: header and tabs, ribbon, scene tree and inspector panels (floating), view cluster,
  tool card, status bar, command palette, Settings, Home. Their files and ADRs are listed in
  `references/surfaces.md`.
- The person's work: overall size, panels and thickness, materials and grain, edge banding,
  hardware, holes and cutouts — millimetres, sheets, pieces.

## Procedure

1. **Pre-flight audit and five-line brief** before any code: run `references/audit.md` — read the
   inventory, name the subject and context, write the access path, the control and form logic and
   the context-menu admission table. Then the brief: the screen and its owner, the person's goal,
   the one primary action, the density (toolbar / inspector / transient), and what is removed. A
   surface with two primary actions has not been briefed. A surface with states or modes adds its
   **row inventory** before the first edit: which rows each state draws, which fact each row edits,
   and which rows are the same on both sides — a mode is not two independent lists that happen to
   look alike.
2. **Options**: two or three, each with its cost in code and in learned conventions. One option is
   not a design, three is a debate; write the trade-off in a line each.
3. **Choose against the rubric** (`references/checklist.md`), not against taste. Name the criteria
   you used; "looks cleaner" is not a criterion.
4. **Record** an ADR when the decision is not reversible (a new mode, a new gesture, a removed
   affordance, a changed default). A change that makes the user see something different out of the
   box keeps the old behaviour behind a setting, or the owner approves the break.
5. **Implement through the tokens and the shared widgets**, not beside them. If a widget is missing,
   the shared one grows; the feature does not grow a private copy.
6. **Post-flight audit and verify**, then move on. Walk the diff, answer `references/checklist.md`
   line by line with evidence, check the worst case in every state and the exact context-menu set,
   then verify: the default check is headless, the eye check is named explicitly. Both audits live
   in the task note; a UI change without them is not done.

## Human factors

Load `references/human-factors.md` when the decision is about target size, distance, timing,
effort, memory or colour. It carries the numbers and the source for each, so the argument is not
"feels better".

## Verification

Silent by default, so a session never takes the user's screen:

- headless: an `egui::Context` driven with `RawInput` — rectangles, layer order, hit testing,
  texts, focus, the accessibility tree, and that no document revision moved;
- pixels (colour, contrast, translucency, the 55 % panel over the model, the light theme) are not
  covered headlessly: they need an offscreen render to PNG or a live run, and the task says which
  one was used.
- **The content is the worst case, not the fixture's.** The longest string a person can store, the
  narrowest panel, the largest scale, in every state: a picture of `Chipboard` proves nothing about
  `White melamine chipboard 18 mm`.
- **A layout change is judged by its pixels, not by its rectangles.** Render the worst case in
  both themes, inspect native-size crops, write one line per gap/alignment/jump, press every new
  control and toggle each switch before and after. A thumbnail view is not a verification.

A UI change is not done when it compiles. It is done when the result was looked at (AGENTS §4.7).

## Growth

The expert is only as good as its inventory. A change that adds a surface, a gesture or a shortcut
updates `references/surfaces.md` in the same change, exactly as `plan/map.md` is updated for a new
feature. Cite paths, constants and ADR numbers — never copy a colour, a size or a sentence into the
skill, or it will be wrong within a release and quietly outvote the code.

## Stop and ask the owner

- The domain: a new kind of object, a manufacturing rule, a field in the document (AGENTS §4.9).
- A new default the user will meet on first launch.
- A second way to do one thing, a new mode, or a gesture that collides with an existing one.
- Removing an affordance that exists today.
- The rows a state shows, and what each edits: a mode that draws one fact twice (a record and its
  name), keeps an empty row, or repeats the section's caption is a decision, not a layout detail.

## References

- `references/audit.md` — the mandatory pre-flight and post-flight audit, the CAD engineer's lens
  and the verdict block.
- `references/human-factors.md` — Fitts, Hick, feedback budgets, target sizes, contrast, motor rules.
- `references/surfaces.md` — every surface, its file and its ADR; the place of a capability is the
  inventory in `crates/ui/src/inventory.rs`.
- `references/checklist.md` — the review form and the eyes-only list.
- `place-capability` — the inventory row and the places a capability appears in.
- `design-operation` — the state machine, preview, typed input, cancel and undo of one operation.
