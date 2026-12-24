# How a furniture maker thinks and what they expect

Read "The mental model", then only the section of your task.

Numbers below are **typical workshop values**, given so you understand the scale. They are not
program defaults. The project's catalogue, commands and documents win. Never hardcode them.

## The mental model

The maker builds from big to small:

```text
room / place -> cabinet envelope (W x H x D) -> carcass panels -> inner layout (shelves,
partitions, niches) -> fronts (doors, drawers) -> hardware -> holes and fasteners -> edge banding
-> check -> picture for the client / parts for the workshop
```

What follows from this:

- They think in **cabinet and panel names** (left side, bottom, shelf), not in node ids.
- They think in **clear openings and gaps**: "three equal shelves", "2 mm gap around the door".
- A change to one size should carry to what depends on it. Show what will change.
- They repeat the same action many times (10 shelves, 40 holes). Make repeats cheap: keep the last
  used values, apply to all selected, array, copy.
- They choose a **material once per project** and reuse 2–5 of them almost everywhere.
- A mistake costs a real board. Sizes, material, thickness and grain must be visible and exact.

## What every task screen should answer

1. What am I editing? (name, kind, overall size)
2. What are its current values?
3. What can I do next?
4. Is something wrong with it? (collision, too thin, missing material)

## Task: create a cabinet

- Thinks: "600 wide, 720 high, 560 deep, a base unit with a door."
- Needs: type of product, three sizes in one place, a preview before creating.
- Order: type -> W, H, D -> create.
- Next: inner layout.
- Do not ask for details that can be changed later (hardware, banding) in the creation step.

## Task: divide the inside (shelves, partitions)

- Thinks: "two shelves, equal spacing" or "300 from the bottom".
- Needs: click the niche in the model, see its clear size, type a count or a distance.
- Expects: live preview, equal spacing, distances to neighbours shown where they look (in the model).
- Next: another niche, or fronts.
- Equal spacing of n shelves: gap = (clear height − n × thickness) / (n + 1). Lengths are whole
  micrometres, so decide where the remainder goes: search how the fill tool does it and use the
  same rule; if there is none, ask.
- Trap: coordinates from the origin. The maker measures from the bottom or from a neighbour panel.

## Task: edit one panel

- Thinks: "this side is 16 mm white, grain vertical, band the front edge."
- Card order: name -> size (L, W, thickness) -> material and grain -> edge banding -> holes and
  cutouts -> fasteners -> rarely used.
- Edges are understood by picture and by name (front, back, top, bottom as the maker sees them),
  never as edge 1–4. Highlight the edge in the model while pointing at its row.
- Several panels selected: show shared values, "Mixed" for different ones; one change applies to all
  as one undo step.

## Task: choose a material

- Thinks: "the same white as the other panels", or "show me oak decors".
- Recognises a material by **picture first**, then name and code, then thickness.
- Needs in this order: (1) materials already in this project, (2) recently used, (3) the catalogue
  with search by name or code, filters by kind and thickness.
- Expects: large swatch, grain direction, thickness, try on the panel before confirming,
  "apply to all selected / all panels of the same material".
- Two different facts must not be mixed: the **board** (what is cut: it drives the cut list) and
  the **render look** (how it appears in the picture). If both exist, label each clearly and show
  whether the look follows the board.

## Task: edge banding

- Thinks: "front edges 2 mm in the same decor, hidden edges 0.4 mm, back none."
- Needs: a small drawing of the panel with 4 clickable edges, one banding choice, "all edges",
  "visible edges only" if the model knows them.
- Next: the same pattern on the next panel -> offer to apply to the selection.

## Task: holes and fasteners

- Thinks in pairs: "shelf support holes in both sides", "confirmat joining bottom to side".
- Typical grid: 32 mm system, 37 mm from the front edge. Hinge cup 35 mm.
- Needs: choose the fastener, see positions on the model, set count or pitch and end offsets,
  see both mating panels get their holes.
- Warn when a hole breaks through or leaves too little material.

## Task: doors and drawers

- Thinks: "which side does it open, which hinge, what gap."
- Needs: opening side shown in the model, gaps (typically 2–4 mm), number of hinges, preview of the
  open position.
- Hardware choice is a catalogue pick (picture, name, article), not a text list.

## Task: check the construction

- Wants: measure between two faces, see inside (hide door, transparent), find collisions and
  unsupported long shelves.
- Checking must not change the document and must be one key to enter and leave.

## Task: make a picture for the client

- Thinks like a photographer, not a render engineer: "show the kitchen from the door, daylight,
  so the oak looks real."
- Order: view -> frame shape -> light -> quick preview -> final -> small colour fixes -> save.
- Does not know: samples, bounces, clamp. Offer quality presets; hide the numbers under Advanced.
- See `render-screen.md`.

## Task: assemble the workshop output

- Needs: parts list with sizes, material, grain, banding; warnings before export.
- Trust matters most: what is exported must equal what is on screen.

## What the maker does not expect

- A wizard or a modal window that hides the model while asking for sizes.
- A question that has a sensible default.
- Programmer words: node, entity, id, tessellation, payload.
- The same action under two names.
- A control that does nothing in the current state and does not say why.
- Losing the camera position, the selection or typed values after an action.
