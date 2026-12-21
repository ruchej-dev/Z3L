# 0377. Contact surfaces are a ribbon tool with step guides and live highlights

- Status: Accepted
- Date: 2026-12-21

## Context

ADR 0369 authored a node's contact plane and host binding from a Contact plane section inside the
placement card. The section was a form in the inspector with no visual step guidance; an item that
carried a contact plane but no host could only be attached by that form's pick, never by carrying it
in the object move tool; the object rotate tool did not know a bound item at all; and nothing
highlighted the contact surface under the hand while a piece moved.

## Decision

- **Ribbon group.** A contact surface is a thematic ribbon group `furniture.contact` on the
  Furniture tab with four cells: *Set contact plane* (`furniture.contact.plane`, arms the plane
  pick), *Place on contact* (`furniture.contact.place`, arms the host pick), *Detach from host*
  (`furniture.contact.detach`, dispatches `node.contact.detach`) and *Clear contact plane*
  (`furniture.contact.clear`, dispatches `node.contact_plane.clear`). The four inventory rows move
  from `Card` to `Ribbon` and name scene-family artwork (`contact-plane`, `contact-place`,
  `contact-detach`, `contact-clear`). The placement card no longer draws a Contact plane section;
  the plane flip toggle is dropped from the interface (the plane pick writes the picked face's
  outward normal; the engine still stores any valid normal).
- **Step guides.** While the plane pick is armed the status bar names the object's surface step
  (`ContactPlaneArmed`); while the host pick is armed it names the opposite host-face step
  (`ContactHostArmed`); Escape drops an arm for free and a click writes one command and one undo
  entry. The armed contact gestures block the gizmos as before, and a hover previews the plane or
  the host face and ghost (`app/src/contact_gizmo.rs`).
- **Carry lands on contact.** A single item carrying a contact plane — bound or not — previews the
  attachment when the pointer rests on an opposing allowed host face: the face is highlighted live
  (`paint_world_face`), the ghost shows the landing placement, the status bar names the drop step
  (`ContactStepDrop`) or the slide step (`ContactStepSlide`), and the drop dispatches one
  `node.contact.place` (placement and binding in one undo entry). A bound item still slides on its
  own face; an unbound item carrying a plane that is dropped away from a valid face still moves by
  `node.placement.set_many`. The host face a bound item slides on is highlighted while the carry is
  in hand.
- **Bound items turn on their normal.** The object rotate tool reads the single bound item's host
  face normal; only the ring about that normal is granted an angle (through the rotate rule) and any
  other ring is held at zero with the `ContactStepSpinLocked` step sentence, so the write guard never
  sees a lift or tilt. The host face is highlighted live during the turn, and the status bar names
  the spin step (`ContactStepSpin`). One spin is one undo entry and keeps the contact point.
- **No schema change.** The commands, properties and write guards of H3/H4/H5 stay the engine
  surface; only the surface that offers them and the gestures that drive them change.

## Consequences

- A maker reaches contact authoring from the ribbon with a typed cell and a step sentence in the
  status bar, carries an item onto an opposing host face as a gesture, and turns a bound item only
  about its contact normal while the host face is visible.
- The placement card is a pure placement form again; `node.contact_plane.set/.clear/place/detach`
  have one home (the ribbon) and no card row.
- `ContactArm.flip`/`Editor::toggle_contact_flip` are removed with the card toggle; a flipped plane
  normal is authored through the engine API only.
