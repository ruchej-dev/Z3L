# 0295. A fastener line becomes the joint when it names the board it stands against

- Status: Accepted; settles the open question `plan/questions.md` held about the authored fastener row
  and the joint, and adds the joint to what a selection may name; no earlier decision is amended
- Date: 2026-12-13

## Context

K13 landed the joint as a project record — the panels it joins, the surface each contributes, the
stretch of the host's end, the rule and the plug — and left the card with two kinds of the same fact:
the fastener line a person authors on a board's end (O35, `model::Fastening`) and the joints that name
the board. The card could read a joint and switch its contact patch off, and nothing in the interface
could author one: `connection.create`, `connection.joints.set` and `connection.rule.set` were the
API's, and the board behind a line was guessed from the geometry.

The open question was whether the joint **replaces** the authored line or **stands beside** it. K3,
whose behaviour the domain follows, has one authoring surface and it is the panel's end: a line lists
its ends and never asks for the board behind it; the contact patch is what the line measures when the
board is there. A workshop therefore does not think of two objects, and an interface that offered two
would be the second way to do one thing this project refuses.

## Decision

**The line a person authors is where a joint is born.** The card's fastener row keeps its record and
its stretch, and gains one control: the board it stands against. Naming that board is one act —
`connection.join` — which authors the joint from the line's own record, stretch and end and removes
the line in the same revision, so one end is never drilled twice and one undo press brings the line
back.

- **The boards offered are the ones the end really meets**, measured by the same rule the joint is
  refused by (`Project::standing_against`, `Project::facing_face`): a board the end does not touch
  presents no face, so offering it would be offering a refusal.
- **A line that names no board stays a line.** A removable shelf touches nothing and is still
  screwed; the joint of one panel is a run on that panel (`MIN_JOINTS = 1`), so nothing is forced.
- **The joint measures the contact patch** from birth, because naming the board is what makes the
  measurement possible; the switch turns it off.
- **The joint's rule is its own, and the derivation reads it.** `Catalogue::fastener_positions_by`
  answers the rule a joint names before the record's, and the card's count, the viewport's holes and
  the order package read that one answer — a field nobody derives from is a picker that lies.
- **A joint is selected by its own id.** The selection keeps it beside the node list
  (`Selection::joint`), a click on the fasteners a joint places names it (the copies are drawn under
  the joint's id, `FasteningPart::source`), and the card shows the host board's card with that joint
  named. A click on a node takes the joint back out, exactly as a click on a joint clears the nodes.

## Consequences

- The authored row and the joint are one authoring surface, so the card lists ends and not two kinds
  of thing; the fittings table keeps its rows for hand-authored lines and the `joints` table carries
  the joints (K13).
- The selection now names two kinds of thing: nodes and joints. A joint is never a member of a node
  selection — no modifier adds it — because it has no body and no action that takes several of them.
- A viewport gesture that authors a joint from two picked surfaces (an end, then a board) is still
  owed: it is a new armed mode, and the row's picker is the door that landed here.
- A line whose end is a contour segment offers no picker and stays a line: `facing_face` measures the
  four rectangle ends, and a curved end has no plane a board's face lies in. The gap is in
  `plan/debt.md`.
