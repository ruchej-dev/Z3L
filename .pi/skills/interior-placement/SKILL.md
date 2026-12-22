---
name: interior-placement
description: "Place an interior asset or fitting on a contact plane: the class names the allowed surfaces and hosts, the ContactPlane record holds the asset's local contact point and outward normal, insertion and move pick an opposing host face within tolerance, keep yaw and slide in the host plane, persist the host node, face and 2D contact coordinates, carry the item when the host moves, and refuse lifting or forbidden hosts. Use when placing or moving a pendant, handle, sink, chair or decor prop, or when editing contact-plane records."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: interior-placement
---

# An asset sticks to its contact plane

## Execution contract — read before placing or moving

1. Read the target class row and the actual `ContactPlane` record before choosing a host. Class rules are constraints, not suggestions.
2. Inspect candidate host faces and world/local transforms. Do not guess a face id, normal, contact point, yaw or tolerance.
3. Use the placement query/command path already implemented; do not write document fields directly or emulate placement with free translation.
4. Prove the opposing normals, allowed host class, stored face binding and 2D contact coordinates. Test host movement and undo/redo.
5. If no valid host exists or the intended surface is ambiguous, stop and ask; do not relax class or tolerance rules to force placement.

An interior asset is not placed by free coordinates alone: its class names the surfaces and host
classes it may use, and its `ContactPlane` record names the local point and outward normal that
touch the host. One gesture picks the host face whose outward normal opposes the asset's plane
normal, matches the point and normal, keeps the asset's yaw, and stores the host binding with the
placement. The model is in `crates/model/src/contact.rs`, the placement guard and host propagation in
`crates/model/src/project/contact_cmds.rs` and `crates/model/src/project/move_query.rs`, and the
commands in `crates/engine/src/node_cmds.rs`.

## 1. Read the class first

`docs/domain/classes.md` is the class authority: `contact` lists the allowed surfaces (`floor`,
`wall`, `ceiling`, `underside`, `surface`, `face`, `edge`, `niche`), and `host` lists the allowed host
class prefixes. Existing rules that matter:

- a chair `80.01` and a table `30.01.01` stand on the floor and move only in its plane;
- a pendant `85.01` hangs from the ceiling or a permitted `10.11`/`10.01` underside;
- a sink `60.01` accepts only a worktop `20.01` host;
- a handle `50.04` clings to a facade face under `10.2`;
- an unclassified node has no class restriction; a node without a plane stays free, but an explicit mate can attach an unclassified plane pair.

A classified insertion uses its allowed surfaces and hosts; explicit mate uses the registered class-pair check below.

## 2. The ContactPlane record

A node (or a part document's root) carries optional `contact.planes` (a validated
`ContactPlanes` set). Each `ContactPlane` has:

| Field | Meaning |
|---|---|
| `id` | stable plane id on this node |
| `origin` | local contact point in the node frame, whole micrometres (`Length`) |
| `normal` | local outward unit normal pointing from the asset into the host |
| `u` | local unit tangent; v = normal × u |
| `primary` | optional primary flag |
| `support` | optional 2D support outline in the local contact plane (`Length` pairs) |
| `cutline` | optional closed `Path` cutline contour in the local contact plane |

Write one plane with `node.contact_plane.add` (`{"node": id, "plane": { "id", "origin", "normal", "u", ... }}`),
replace it with `node.contact_plane.set`, remove it with `node.contact_plane.remove`, flag it with
`node.contact_plane.primary`, and clear the whole set with `node.contact_plane.clear`; removing or
clearing drops any host binding that named the plane as source or target. A host binding names both
the source plane id and the target plane id (`node.contact.place`). On the Furniture tab's
`furniture.contact` ribbon group and the shared `Contact planes` inspector panel, *Add from face*
(or *Set contact plane* on the ribbon) arms a click on the object surface: it picks the local origin
and outward normal, the plane previews under the pointer, the status bar names the step, and the
click writes the record in one undo entry; the panel lists the planes, selects one for *Set primary*
/ *Remove plane* and carries the view-state `Highlight contact plane` switch; *Clear contact plane*
clears the whole set in one undo entry and Escape drops an armed pick for free. The property is validated on every load and every
write, so a bad normal or an open cutline is a readable refusal. A part document's root may carry
the plane so a catalogue asset brings its contact geometry with it.

## 3. Pick the host and attach

For explicit mating, both bodies must hold the named planes. Read the properties in `z3l query <scene.z3l> node --id <node> --full` or the inspector; never infer a plane id from a face index. `Project::contact_attachment` in
`crates/model/src/project/contact_cmds.rs` rejects missing planes, self/subtree hosts and forbidden
registered class pairs (unclassified items/hosts bypass that class-pair check). An explicit mate
aligns the normals anti-parallel even when originally not opposing; `mate_planes` applies shortest
rotation (same-direction normals use the source tangent) then the requested spin. The 15° tolerance
belongs to candidate snapping and the bound-move guard, not a universal explicit-mate refusal.
Use the stored source/target tangent frames, not a manually chosen world point.

```json
{"command":"node.contact.place","params":{
  "node":12,"plane":1,"host":7,"target_plane":2,"slide":[0,0],"spin":0
}}
```

Example ids are illustrative. In `NodeContactPlace` (`crates/engine/src/node_cmds.rs`), all four
ids are required; slide (micrometres along target u/v) and spin (millidegrees) default to zero.
Old `point` and `normal` fields are not accepted. The placement and `contact.host`
(`ContactHost`: host, source_plane, target_plane, face, offset, u, v, rotation) are persisted in
one revision and one undo entry. The preview uses `contact_place_attachment`; dispatch through
the command and validate any derived cutout too. A missing plane, wrong class or invalid cutout
refuses without writing. *Move to…* picks a target; *Mate by contact* explicitly picks both planes.
Tab cycles valid candidates and Escape cancels the draft.

## 4. Move and insertion gestures

- **Insertion:** the insertion arm carries the record's class and, when its part document has one,
  its `ContactPlane`. It accepts only a pointer face whose normal opposes the plane normal and whose
  host class is allowed; the ghost is placed with the plane's origin, normal and yaw. A click writes
  the instance, its class, plane and host binding together. A record without a plane stays free.
- **Moving a bound item:** a drag or `node.placement.set` may slide the contact point on the host face
  and turn the item about the face normal, updating the binding's `u`/`v` and rotation. The translate
  tool constrains a single bound item to its host face plane, so a pointer carry slides and stays on
  the face while the host face is highlighted and the status bar names the slide step. Lifting the
  contact point off the host face plane is refused (`OffPlane`), and a free-move handle that would
  only lift is refused with that sentence without writing; tilting the normal away from opposition
  is refused (`NonOpposing`); the vertical axis stays locked for a horizontal contact. In the object
  rotate tool a bound item turns only about its contact normal: any other ring is held at zero with
  the locked step sentence, the host face is highlighted live, and one spin is one undo entry.
- **Candidate pairs and toggles (U217):** `Consider contact planes` on Move/Rotate
  (`GizmoSettings::contact_move`/`contact_rotate`, cluster checkbox and Settings › View) gates them.
  Move collects valid `(source, target)` pairs within 48 pt, scores screen distance plus minimal
  rotation/translation, and keeps the active pair with 28 % hysteresis; `Tab`/`Shift+Tab` or a
  candidate marker cycles it, a tie without the pointer over one snaps nothing, depth-tested
  source/active/other outlines show it, and the status names body and `Plane N`. Multi-selection
  refuses with a sentence and writes nothing; Escape or leaving the catch clears the preview freely.
- **Explicit mate (U217):** *Mate by contact* in `furniture.contact` picks the moving body's source
  plane then a target plane on another body, previews the ghost and writes one `node.contact.place`
  (one undo). It calls `model::mate_planes` with zero spin: anti-parallel normals, a same-direction
  pair flips 180° about source `u`, otherwise the shortest arc; deterministic and spin stays free.
  One selected piece is required; multi-selection is refused with a sentence.
- **Landing on contact:** carrying an unbound `ContactPlane` item in the object move previews the
  scored mate on the best target plane (ghost, depth-tested plane highlight, step naming body/plane)
  and the drop dispatches one `node.contact.place`; away from a valid plane it keeps a plain move.
- **Rehosting:** moving to another valid host previews `contact_place_attachment` first and writes
  one `node.contact.place` on the drop; a bound carry previews another valid target plane the same way.
- **Magnetic turn (U217):** an unbound body with the Rotate toggle on snaps when a ring brings a
  source plane within 15° of opposing a nearby target plane (260 mm/120 mm): both planes highlight,
  the status names the target, and release writes the exact anti-parallel orientation in one undo.
- **Detach:** `node.contact.detach` clears `contact.host` and keeps the item where it stands; the
  ribbon's *Detach* cell and the panel's *Detach* button run it (one undo entry) when a node is
  bound. Deleting a host detaches every surviving item bound to it in the same revision and keeps
  each placement.

## 4.1 A cutline derives a cutout on the host panel

A `ContactPlane` may carry a closed `cutline` `Path` in its 2D contact-plane coordinates: `origin` is
the plane's origin, use the stored plane tangent frame for the cutline; the host binding stores its face-local
coordinates using `face_basis(normal)`. Verify the conversion in contact_cutline. While the item is mounted on a panel's large face (a worktop for a sink), the
cutline becomes an ordinary through cutout on that panel and the item stores a `contact.cutout`
(`DerivedCutout { host, machining }`) link. The cutout recomputes when the item slides or turns on the
face, moves to the new host on `node.contact.place`, and disappears on `node.contact.detach` or when
the plane is cleared, each in the same undo entry. A cutline on a non-panel host, on a panel edge, or
outside the host's core or overlapping another cutout is a named refusal and writes nothing.

The manual counterpart is `panel.cutout.cut` (`PanelCutoutCut { panel, contour, depth, face }`), which
takes a closed `Path` in nominal panel-local coordinates and writes one cutout. On the panel card's
Machining section the *Cut by contour* button arms the polyline tool on the panel's face; closing the
ring maps it to panel-local coordinates and dispatches the same command (a ring drawn on a plane not
parallel to the panel face is refused). A derived cutout is an ordinary machining record, so the
existing cutout row edits its depth, face and contour, and the diagnostics and order package see it.

## 5. Host motion carries the item

When a host moves or turns (`node.placement.set`, `node.placement.set_many`, a gizmo release, or any
command that writes placement), every node bound to it is re-derived from the host's new world frame
in the same revision: the contact point follows the face, the item rotates with the host and the
item's own children follow. The binding is not rewritten to new coordinates; only the derived
placement changes, so undo restores both the host and the carried item in one step.

## 6. Refusal and edge cases

- Automatic candidates/bound moves use the opposition tolerance; explicit plane-to-plane mate may
  rotate to exact opposition. Do not substitute free translation or relax the guard.
- A forbidden registered host class is refused even when the normal opposes; see §3 for unclassified cases.
- A host that is the item itself or inside the item's subtree is refused.
- A bound item cannot be lifted through free space, moved through the host plane, or left off its
  face; detach first with `node.contact.detach` if free placement is intended.
- An asset without a `ContactPlane` keeps the older free placement and class-surface behaviour.
- A hostile file's normal, rotation, offset, support or cutline is validated when the property loads;
  an unsupported file field is a readable error, never a panic.

## 7. Verify

Run the model, engine and UI tests that hold the rules:

```sh
cargo test -p model --lib contact_cmds
cargo test -p model --lib contact_cutline
cargo test -p engine --lib contact_tests
cargo test -p engine --test contact_shapes
cargo test -p engine --test contact_cutout
cargo test -p ui --lib placement_card
cargo test -p ui --lib the_insertion_arm_reads_a_contact_plane
cargo test -p ui --lib a_cutout_drawn_on_a_panel_face
cargo test -p app --bin z3l the_contact_plane_is_picked_on_the_object_surface_in_one_undo
cargo test -p app --bin z3l the_contact_attach_picks_an_opposing_host_face_and_writes_one_binding
cargo test -p app --bin z3l a_bound_item_slides_on_its_host_jumps_to_another_and_refuses_a_lift
cargo test -p app --bin z3l an_object_carry_lands_on_an_opposing_host_face_by_contact
cargo test -p app --bin z3l a_bound_item_turns_only_about_its_contact_normal_with_the_host_face_highlighted
```

Then run `cargo xtask ci`: it runs the workspace tests, `cargo xtask ui-rules` (the card button and
insertion refusals live on the shared surfaces) and `cargo xtask skills` (this file). Write a recipe
or a scene test on a copy, never on the owner's file.
