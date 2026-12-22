# Eyes, hands, attention, memory

Use these to argue a decision. "Feels better" is not an argument.

## Attention: the model is the work

- While designing, the maker looks at the **model**. Every trip of the eyes to a panel and back
  costs time and can lose the place.
- Show the number near the object it describes (tool card, dimension in the view).
- Highlight in the model what the pointed row is about. This removes the need to decode names.
- One thing at a time may demand attention. No blinking, no popups that nobody asked for.
- Quiet by default, strong colour only for the selection, the primary action and problems.
- During a multi-step operation keep the panel, the camera and the selection where they were.

## Eyes

- People scan, they do not read: labels in one column, values in one column.
- Sharp vision covers a very small area. Things compared together sit next to each other.
- Proximity makes a group; a gap separates groups. Frames around everything add noise.
- A change far from where the person looks goes unnoticed. Put feedback near the action.
- Colour is never the only signal: add an icon, weight or shape.
- Contrast at least 4.5:1 for text, 3:1 for icons and borders, in both themes
  (`theme::contrast_ratio`).

## Hands

- Right hand on the mouse, left hand near Esc, Shift, Ctrl and letter keys. Frequent tool keys and
  cancel belong to the left hand.
- Fitts: far and small targets are slow. Put the next action near the last click. Do not make the
  maker travel across the screen between two steps done one after another.
- Targets at least 24×24 pt. Small icons get a larger invisible click area.
- Screen edges and full-width rows are easy to hit.
- Two nearby buttons with opposite results (Apply/Delete) are a trap; separate them.
- Precise dragging is tiring and inexact: every drag also accepts a typed number.
- Popups open next to the pointer but must not cover the thing being edited.
- A popup that opens on hover closes by accident. Open on click.

## Memory

- People hold only a few things in mind. Never make them remember a value from one window to type
  into another: show it or fill it.
- Recognition beats recall: thumbnails, recent items, "used in this project".
- Keep the same place for the same thing. Muscle memory breaks when buttons move.
- Keep the last used values of a tool.

## Deciding

- Hick: more equal options, slower choice. Group them; show the frequent ones first; search the rest.
- A good default is better than a question.
- Progressive disclosure: basic visible, advanced one click away and findable.

## Mistakes

- Prevent first (limits, disabled with a reason), undo second, ask last.
- Confirm only what undo cannot restore. People click "Yes" without reading.
- A mode the person cannot see causes errors. An armed tool shows itself at the pointer and in the
  status bar.
- Never lose typed input because of an error, a switch of panel or a closed section.

## Response time

- under 0.1 s: feels direct;
- under 1 s: train of thought holds;
- over 10 s: attention leaves. Show progress, estimate, allow other work and Cancel.

## 3D work

- Gizmos keep a constant screen size.
- A snap point is shown before the click.
- The camera never jumps without a request.
- Camera gestures already defined by the project are never taken for something else.
