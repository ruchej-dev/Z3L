# 0365. A contact cutline derives a cutout on its host panel

- Status: Accepted
- Date: 2026-12-20

## Context

ADR 0362 gave an item a `ContactPlane` with an optional `cutline` contour, and the panel body still
blocked contact by the box around it: a sink seated in a worktop cutout was refused as inside the
panel, and a cutline had no effect on the host. K3's `CutLine` auto-cut is a useful behaviour but its
hidden scene contour is not our shape: a maker needs one ordinary cutout they can read, edit and see
in the cutting list, and a manual way to cut any closed contour without an item.

## Decision

- **Real contact surfaces.** A `ShapeProvider` (`model::ShapeProvider`) is installed on the session
  like the contact adapter. `mesh::panel_shape` builds a panel's body through its machining plan and
  `mesh::constructive_shape` builds a constructive body through the kernel; the port measures those
  bodies by their real cutouts, so a ball passes through a panel opening and stops on its rim and a
  sink in a cutout worktop is legal while a solid worktop refuses it. A session with no provider
  keeps the world-box reading.
- **Cutline plane.** The cutline's 2D `(u, v)` coordinates are in the item's local contact plane at
  `plane.origin`, with the deterministic `face_basis(plane.normal())` axes. While the item is mounted
  on a panel's large face, the contour is mapped rigidly onto that panel's local XY and becomes an
  **ordinary through cutout** on the panel, not a hidden contour and not a new machining kind. A
  cutline on a host that is not a panel, or on a face that is not a large face, is a named refusal.
- **Link and lifecycle.** The item stores `contact.cutout` (`DerivedCutout { host, machining }`) so
  the host panel's cutout record keeps its id across a slide or turn. Attaching writes or updates the
  cutout in the same revision and undo entry; sliding or turning the item recomputes it in the same
  revision; rehosting removes the old record and writes the new one; detaching or clearing the plane
  removes it. The cutout obeys the ordinary cutout rules: outside, overlapping or core-splitting
  contours are refused by the same named errors, and nothing is written on refusal. A copy of an item
  drops the link, and removing a node removes its derived cutout from its host.
- **Manual cut by contour.** `panel.cutout.cut` takes a panel, a closed `Path` in nominal
  panel-local coordinates, an entry face and a depth, validates it as the same cutout record and
  spends one undo entry. The panel card's Machining section offers *Cut by contour*: it arms the
  polyline drafting tool on the panel's face, maps the closed ring rigidly onto the panel's local XY
  (refusing a drawing on a non-parallel plane) and commits the same command. A contour drawn as a
  rectangle, circle or chain is therefore one ordinary cutout record with one undo entry.

## Consequences

- The host panel's body, diagnostics, cutout list and order package all see one stored cutout; the
  item's link is the only derived data and can be removed with its owner.
- A panel with a through or blind cutout is measured by its real surface for contact, drag, write
  guard and boolean overlap reports; a session that did not install a shape provider keeps the box.
- Removing a derived cutout by hand leaves the link stale until the next slide or detach; a slide
  writes a fresh record under a new id, and detach clears the link.
