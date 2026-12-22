# Desktop layout, states and keyboard

## Regions of the window

Each region has one job. Put a control where its job is.

| Region | Job | Never put here |
|---|---|---|
| Header, tabs | document and place switching | tools |
| Ribbon | creating and tools, stable order | properties of one object |
| View cluster | how I look and how I move | document editing |
| Scene tree (left) | find, select, show/hide | property editing |
| Inspector (right) | properties of the selection | global settings |
| Tool card at pointer | numbers of the running tool | anything unrelated to the tool |
| Status bar | next step, live values, progress, result messages | buttons needed for the task |
| Dialog / window | a task with its own space: picker, settings, export | simple property editing |

## Spacing and alignment

Take every value from `theme.rs`. The intent:

- related controls: 1 step (4 pt); between groups: 2–3 steps (8–12 pt);
- one label column per card, one right edge for fields;
- numbers right-aligned, text left-aligned;
- a caption belongs to the group under it: more space above it than below;
- target size at least 24×24 pt;
- no half-empty column beside a full one; empty space belongs to the model or a preview.

## Reading order

Top to bottom, left to right, in the order the work is done. Identity first (what is this), then
the most changed values, then rare ones, then destructive. The primary button sits at a fixed place
at the end of the flow and does not move when content above scrolls or folds.

## Widths

- Design for the narrowest width first, then let the content stretch or add columns.
- The longest real string decides: `White melamine chipboard 18 mm`, and its Russian form
  (usually about 30 % longer than English).
- Truncate with an ellipsis and one tooltip, or wrap. Never widen the panel for a string.
- Check 100 % and 200 % scale.

## States: design all of them

| State | What the surface shows |
|---|---|
| Nothing selected | what to do ("Select a panel"), or the creation action |
| One selected | values |
| Several | shared values, "Mixed", the count, what a change will affect |
| Empty list | one sentence plus the add button |
| Disabled | control stays in place, reason in tooltip or note |
| Error | sentence next to the field: what happened, what to do; input is kept |
| Busy | progress where the eye already is, Cancel, the rest still usable |
| Out of date | the old result is marked, one button refreshes it |
| Long value | truncated, same layout |

Switching a mode keeps the same rows in the same order. Nothing above the pointer changes height
because of a click below it.

## Keyboard and mouse

- Tab order equals reading order. Focus is visible.
- Enter commits the field, a second Enter runs the primary action. Escape cancels one level:
  field, popup, window, tool, container, selection.
- Letter shortcuts never fire while a text field has focus.
- Every frequent action has a key or a command palette entry. Keys are registered once in
  `crates/ui/src/inventory.rs`.
- Click and drag are separated by a distance threshold, never by time.
- The wheel over a list scrolls the list, not the 3D view behind it, and does not change a number.
- Opening a popup or window must not move the camera or change the selection.

## Feedback timing

| After | Show |
|---|---|
| the press | pressed/active look, immediately |
| under 0.1 s | the result itself |
| over 0.25 s | that work is running |
| over 2 s | progress and Cancel |
| done | the result, and a short status sentence if it is not obvious |

## Words

Label a field with the thing ("Thickness"), a button with the verb ("Render"). Use the maker's
word from `PROJECT.md` and `docs/domain/`. One word per idea everywhere. Error text is a full
sentence with a next step.
