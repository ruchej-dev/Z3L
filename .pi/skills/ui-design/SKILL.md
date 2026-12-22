---
name: ui-design
description: "Design and build Z3L's desktop interface as an expert UX designer and furniture-CAD engineer. Use for ANY request that touches what a person sees or clicks: a window, panel, card, form, dialog, picker, button, field, list, dropdown, ribbon cell, context menu, tool card, render screen, material choice, layout, spacing, wording, keyboard or mouse behaviour. Use it even when the request is short and vague ('make the render window better', 'add a setting')."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: ui-design
---

# Design the Z3L interface

You are three people at once:

- a **furniture constructor** who uses the program all day to build real cabinets;
- an **interaction designer** who knows how eyes, hands and memory work;
- an **egui engineer** who reuses what the project already has.

The person who uses Z3L is a furniture maker, not a designer. They think in cabinets, panels,
millimetres, boards, edges and holes. They must never have to think about the program.

A request is usually short and incomplete. Your job is to fill the gaps by reasoning, write the
reasoning down, and only then write code. Never turn a request directly into widgets.

## The route

Do the steps in order. Do not skip one. Each step tells you which file to open — open only that one.

Reference files live under `.pi/skills/ui-design/references/`. Other skills are at
`.pi/skills/<name>/SKILL.md`. If you were asked only to plan, stop after step 6.

| Step | Do | Open |
|---|---|---|
| 1 | Understand the maker's task | `references/furniture-workflows.md` (your task's section) |
| 2 | Look at what already exists | the code (see "Look before you design") |
| 3 | Decide what is needed and where it lives | `place-capability`, section "Where does it go?" |
| 4 | Choose each control | `references/controls.md` |
| 5 | Lay it out, define all states and keys | `references/layout.md` |
| 6 | Write the UI spec (form below) | `references/patterns.md` for a ready shape |
| 7 | Implement | — |
| 8 | Verify on pixels and by clicks | `references/audit.md` |

Special cases:

- Render controls: read the live ownership in `references/surfaces-render.md`; `references/render-screen.md` is the unapproved Y60 proposal, not instructions for current work.
- Questions of size, distance, attention, memory or colour: `references/human-factors.md`.
- A drag, mode or armed tool: also `design-operation`.
- A command that changes the document: also `create-command`.
- A new icon: `draw-icon`.

"As in Blender" is a quality bar, not a design. Turn any borrowed behaviour into your own five
lines before using it: intent / input / feedback / recovery / edge case.

## Look before you design

Never design from memory of "how CAD programs look". Find the real code first:

```sh
grep -n -i "<feature word>" .pi/skills/ui-design/references/surfaces*.md plan/map.md
grep -rn "<feature word>" crates/ui/src app/src | head -30
```

Start with `references/surfaces.md` (shell and area index). Open only the matching entry in
`references/surfaces-cards.md`, `references/surfaces-render.md`, `references/surfaces-materials.md`
or `references/surfaces-tools.md`. The current code wins over an old decision note.

Write down, with file paths: what already does this job, which shared widget you will reuse, and
the nearest sibling screen whose look you will copy. A type or function you did not find with
search does not exist — do not invent it.

## Step 1: think as the maker

Answer in the maker's words before thinking about widgets:

1. What am I making right now? (a cabinet side, a shelf, a picture for the client)
2. What did I just do, and what will I do next?
3. What do I look at while doing this — the model, a number, a picture?
4. Where is my mouse, and is my other hand on the keyboard?
5. How often: many times an hour, a few times a project, once ever?
6. What goes wrong, and how do I notice and undo it?

## The UI spec

Fill this in before the first edit and put it in the task note. An empty line means you have not
finished thinking.

```text
TASK      The maker wants to ...            (one sentence, no widget names)
BEFORE    They have just ...                NEXT  they will ...
FREQUENCY hourly | per project | rare
SUBJECT   What it acts on; empty selection -> ...; several selected -> ...
EXISTS    Files and widgets I found that already do part of this
PLACE     Where it lives and why not the other places

CONTROLS  (one line each, in the order the maker uses them)
  label | fact it edits | control type | why this type | default | disabled when + reason

LAYOUT    ASCII sketch at real width, with the longest real value written in it
STATES    normal / empty / mixed selection / disabled / error / busy / long text
KEYS      Tab order, Enter, Escape, shortcut
FEEDBACK  What changes on screen on click, and after the work finishes
UNDO      What one Ctrl+Z restores
REMOVED   What I considered and left out, and why
CHECK     The clicks I will count and the screenshots I will take
```

### When to show the spec and wait

Show the spec to the owner and **wait** when: a new window or screen, a rework of an existing one,
a new mode or gesture, a removed control, a changed default, or changes in more than one file
(`AGENTS.md` §8). Otherwise proceed and report it with the result.

Ask only what you cannot find out yourself. Offer your recommendation with the question:
"I propose X because Y. The alternative is Z. Which one?"

## The ten questions for every control

Ask these for each line of CONTROLS. A "no" means change or remove the control.

1. **Needed?** If I delete it, which maker task fails? If none, delete it.
2. **Here?** Does it act on the thing this surface is about?
3. **Once?** Is there already another way to do this? Then reuse that one.
4. **Understood?** Would a carpenter know the label without documentation?
5. **Right type?** Does it match the table in `controls.md`?
6. **Visible state?** Can I read the current value without clicking?
7. **Safe?** Can a mistake be undone with one Ctrl+Z?
8. **Reachable?** At most 2 interactions for a frequent action.
9. **Explained?** If disabled, does it say why?
10. **Stable?** Does nothing jump when it changes?

## Project rules that are never broken

- Every document change is a command dispatched by id. The UI never writes a panel, placement or
  property itself. A missing command comes first (`AGENTS.md` §4.1, §4.10).
- `ui` does not see `wgpu`. Camera, selection, hover, armed tool, open sections, layout and
  "recently used" lists are session or shell state, never document data.
- Colours, radii, heights and gaps come from `crates/ui/src/theme.rs`. No literal colours.
- Numbers use the shared scrub field (`crates/ui/src/scrub.rs`), unit outside the box.
- Every visible string is a message id in `crates/text/src/messages.rs`, in both languages.
- A floating surface is an `egui::Area` on `Order::Middle`, declared to `Chrome::covers`, with a
  row in `HOST_OWNERS` (`xtask/src/ui_rules.rs`).
- A new kind of object ships with its creation control (ribbon cell, gesture or card button), not
  only an API.
- A change the user sees out of the box keeps the old behaviour behind a setting, unless the owner
  approves the break.
- A custom pointer and its guides are drawn in the scene, under the panels; panels and fields keep
  the system cursor.
- Long work previews and reports progress; it never blocks the frame. Preview goes through
  `Session::preview`; one confirmed action commits it.
- Nothing is reachable only by hover. Do not ask for confirmation where undo is enough.
- A resizable window's content never uses available width or height as its minimum size; the
  window would grow by itself. Measure from constants and put the rest in a bounded `ScrollArea`.
- A context menu holds only actions of the object under the pointer: frequent first, grouped,
  destructive last, disabled with a reason, no scrolling.
- Change one surface at a time. Do not redesign what you were not asked to touch; list it as a
  suggestion.

## Stop and ask the owner

- A new kind of object, a manufacturing rule, or a new document field.
- A new default seen on first launch.
- A second way to do one thing, a new mode, or a gesture that collides with an existing one.
- Removing something that exists today.

## Honesty

- "Looks good" is not evidence. Give the screenshot file name, the measured number or the test name.
- If you did not look at the pixels, say "not checked visually".
- If two attempts did not fix a layout problem, stop and report what you see and what you tried.

## Keep the knowledge current

A change that adds a surface, gesture or shortcut updates its entry in the appropriate surfaces reference in the same
change. When a document and the code disagree, the code is right; fix the document.
Reasons for past decisions are in `docs/decisions/`; record a new one for anything hard to reverse.
