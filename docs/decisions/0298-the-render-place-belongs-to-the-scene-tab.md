# ADR 0298 — The render place belongs to the scene tab, and a scene keeps its own picture

Status: Accepted (2026-12-15)

The final render was a tab of its own, first in the tab row and beside the File menu (ADR 0211,
ADR 0250). It rendered whichever document was active, while its numbers, its run and its picture
lived once in the window. Two consequences were reported by the owner: a person could not tell which
scene the render belonged to, and switching documents showed the previous cabinet's plate.

A render is a mode of one scene, so it is a mode of that scene's tab:

- the tab row carries documents alone; the header has one **Render** cell that opens the render place
  of the scene in front, and pressing it again goes back;
- the render place names the scene and the camera it is about, and carries a **Back to the scene**
  button; Escape and the document's own tab are the other two ways back;
- every document owns its render place — its settings, its run, its last picture and its kept image —
  so a document switch shows that document's render or its own scene, never another cabinet's image;
- a run in flight keeps running when the person goes back to the tree or opens another document; the
  frame polls every tab's render place, and only the tab whose run is live asks for repaints.

ADR 0250's place-inside-the-workspace and its picture-is-the-surface clauses stand. Its tab in the
tab row and the window-global picture are superseded.

Consequences: `RenderPlace` and `render_open` move into `Document`; `HeaderAction::Render` toggles
the active document's flag; `Render` is drawn in the header cluster rather than the tab row; the
page gains a scene-and-camera header and a back action. The place remains shell state, not document
data, and no revision moves when it opens.
