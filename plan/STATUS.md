# Status

STATE: milestone=M7 phase=T task=- state=idle base=7c1875e8da191d659788593cdd93b4d32ff694f6 updated=2026-12-23
STREAMS: agent=J catalog=O prototypes=Q render=Y,L import=I core=A,B,C,D,E,F,G,H,K,M,N,P,R,S,T,U,V,W,X

Read this file first; the two commands print the state and one task, `AGENTS.md` §1.1 orders a broken plan.

## Where we are

(O38). A material is authored in the Render place's window: the library's nodes name each record,
the window previews it in 3D, and its decor states width, height, offset, projection and turn beside
specular, emission, sheen, bump and a normal map (U169, Y14, ADR 0251); a node places its picture by
a scale, two offsets and a quarter turn (Y15, ADR 0252), and the viewport draws its tiling (Y16, ADR
0253). A deleted record keeps its references in danger ink and the default material; a catalogue
plate shows the board's own grain (Y13). A glass front is frosted by its roughness (Y10, ADR 0243),
a varnished board shows a fourth lobe — a weight, a GGX width and its index (Y9) — and the Render
place shows what it traces (Y6, ADR 0250) while the rail's Save row writes the image (Y12, Y14, ADR
0251). The final render has a camera whose lens is the document's (Y11, ADR 0249), a light can be a
window (L2, ADR 0247), the materials are one portable library (Y4, Y8, Y7), and the assistant
reaches a real model over its own wire (J14, J11). A board's four signed trims cut its ends in or
let them out, so the saw's size, the cutter's ring, the mesh, the bounds, the card and the order
package are one derivation, and a resize keeps the numbers (N31, ADR 0240). A node is given a
material on its own card in one undo entry (U129, ADR 0254), and a record names the render material
by the number the library hands out, a lost one still resolving with its gap reported (O16, ADR
0244). The catalogue is called that in code (O19); its shape (O20, ADR 0255), registries (O21),
placement rules (O11, ADR 0260) and starter package (O22) are built, its tables checked when the
directory loads, and the program carries its own plain boards by thickness outside every package
(O36). A frame is one part (G5). A milling cuts the part out under the cutter a record names,
leaving that radius at every corner, and a record whose tool left the park says so on the panel
(O12). A panel's card reads what is cut out apart from what is screwed in: a line of fasteners names
the end it runs on, and a catalogue record is inserted by pointing at the face it hangs on (O14).
The tools have a section of their own and a drill answers its diameter, cutting length and point
angle (O37); a hole is drilled by two clicks and the segment's card names both bores and the panels
the axis crosses (K10, ADR 0272). A fastener drills through the line in its own model: the placed
instance composes the part document's segment into the scene, and the placement's switch turns the
drilling off without deleting the line (O39, ADR 0272). A selection of thousands costs the frame its
own size and not the document's: 7 868 selected nodes cost 10 ms where they cost 745 (K19,
`docs/performance.md` §1.2). A turned body transforms in its own frame: the axes picker, `Shift+Q`
and the node menu's two rows switch the free move and the free turn between the world's axes and the
piece's own, the workspace remembers the choice, and the object move and turn keep the world's axes
their rule answers in (U152, ADR 0280). A stream's checkout starts and closes its own task in the
two files it owns, and the primary folds its marker into the backlog after the merge (P34, ADR
0285). After a finished render the Denoise tick and its strength re-blend the kept pair into the
shown picture and the next Save without tracing a sample, and `--denoise-strength` names the same
share on the command line (Y23). One command bands a matched panel set from one catalogue record —
all rectangle edges, a named edge or existing bands, chamfered corners and contour ring segments —
in one revision and one undo entry (`panel.edge_banding.set_many`, N41). A bent panel is its own
entity with a validated bent-wall or chord-arc form wrapping the developed flat body (U218, ADR
0386). The Render place is a hierarchy with collapsible Output, Quality, Save, Light & environment,
Materials and Look sections, a framed picture on a backdrop, status-strip progress,
Draft/Rendering/Settled badges and an empty state, and any viewport leaf can be switched to an
independent live Render pane while the other leaves keep editing (U219, ADR 0387). A photon map
behind `--photon-map` gathers diffuse indirect light and glass and metal caustics at low samples,
off by default (Y26, ADR 0348). J45 bounds phases/idle reads, logs failures, Stop aborts; O50 humanizes registries; Y67 caches GPU scene revisions; O51 edits quotes/stock; U247 pins the chat input field; I11 frees product startup from the test GPU lock; I12 adds the task-scoped changed gate and opt-in GPU suites; Y68 adds adaptive previews and performance modes; J46 makes turns unlimited with optional limits and live status; Y60 splits Render into Setup and Adjust; U240 adds a per-view viewport depth-of-field preview; J47 persists assistant chat sessions with retention and export; Y69 adds a fast render overlay in the camera view; Y71 records faster final-render research; J48 shares one expression calculator between fields and the assistant; U241 adds inline camera look profiles; Y73 makes the camera badge a Quick render button and the overlay strip icon-only; U244 exposes the MaterialWindow view-state API and show_material; J43 teaches the agent to reveal a material after create/edit; U245 adds the runtime UI target registry and generalized view actions; Y72 adds global volumetric fog and light shafts to the final render; U248 researches interference/buildability checks on the contact port; J44 gives the in-panel assistant the UI target registry and generalized view actions; J49 embeds the image-brief workflow skill; J50 makes the assistant check chat mode first and forbids Plan-mode edit attempts.

## Next

Nothing is scheduled on the primary stream: `dev` is the merge center, and the application work is
the `core` stream's, in `z3l-wt/core` (ADR 0359).

## Index

| File | Holds | Read when |
|---|---|---|
| `plan/BACKLOG.md` | one line per task, ids, order, file hints | always |
| `plan/SESSION.md` | the live task: steps, blocker, next command | `state=doing` |
| `plan/debt.md`, `plan/questions.md` | accepted gaps; decisions for the owner | a task touches that area |
| `plan/rename.md` | the pre-release rename: inventory, procedure, gotchas | task R1, or a change that adds a place the product name appears |
| `plan/refactor.md` | design rules, subtask template, order (S7, S8–S22) | any S subtask |
| `plan/archive/done.md` | history up to schema 11 | never, `git log` replaces it |
