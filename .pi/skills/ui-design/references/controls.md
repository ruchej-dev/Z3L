# Which control to use

## Choosing one value out of many

Answer two questions: **how many options (N)** and **how does the maker recognise the right one**.
Use the first row that matches.

| Condition | Control |
|---|---|
| On / off | checkbox |
| Recognised by picture, colour or several facts (materials, decors, hardware, fasteners, profiles, models, HDRI) | **picker field** (below), for any N |
| List the user can add to (catalogue, library, their own records) | **picker field** |
| 2–4 short exclusive options, fit one row | segmented buttons, all visible |
| 5–10 fixed text options | dropdown |
| 11–30 fixed text options | dropdown with a search field |
| More than 30 options | **picker field** |

Two limits to remember: **4** (more does not fit as segments) and **10** (more needs search).
If segments do not fit the panel width in the longer language, use a dropdown.

## The picker field

Use it for materials and any catalogue choice. It is one row:

```text
Material   [swatch] White chipboard 18 m…  [v] [...]
```

| Part | Does |
|---|---|
| swatch + name | shows the current value; full name, code and thickness in one tooltip |
| click on name or `[v]` | small popup: **In this project** (used materials), **Recent** (up to 5), then "All materials…" |
| `[...]` | opens the picker window directly |

Rules:

- Choosing from the popup takes 2 clicks. This is the common case. Keep it fast.
- The popup lists have no duplicates between "In this project" and "Recent". Empty group: hide it.
- Several objects with different values: the name reads "Mixed (3)", swatch is a split/neutral chip.
- Missing record: show its id with a warning mark and offer to pick another. Never silently replace.
- "Recent" is workspace or session state. It is never written into the document.
- Show "Recent" only if there is real history. Never fill it with arbitrary catalogue entries.

## The picker window

```text
+--------------------------------------------------------------------+
| Choose material                                               [X]  |
| [Search name or code…                  ]      24 of 180            |
+----------------+-----------------------------------+---------------+
| All            |  [ ]   [ ]   [ ]   [ ]            | large preview |
| In project     |  name  name  name  name           | full name     |
| Recent         |  [ ]   [ ]   [ ]   [ ]            | code          |
| Favourites     |  name  name  name  name           | thickness     |
| --- families   |                                   | sheet size    |
+----------------+-----------------------------------+---------------+
|                                            [Cancel] [Apply]        |
+--------------------------------------------------------------------+
```

- Opens with focus in the search field and the current value selected and scrolled into view.
- Arrows move, Enter applies, Escape first clears search, then closes without change.
- Double-click applies, but is never the only way.
- Search matches name, code and family; shows the count; says what to do when nothing is found.
- Grid for things recognised by look; table for things compared by numbers.
- Long lists are virtualised; pictures load without freezing the window.
- Window size is fixed or user-resized. It never grows by its own content.
- It should leave part of the model visible.

Check first whether the project already has the window: search for `material_picker.rs`. Extend it;
do not build a second one. If an existing picker behaves differently from this text (for example,
a pick applies immediately), keep its behaviour and propose the change to the owner.

**A panel has two material facts.** The board (cut list) is drawn by `panel_card.rs` and already
opens a picker window (`material_picker.rs`). The render look is the row in `material_slot.rs`,
assigned by `node.material.set`. When someone says "the material dropdown", open both, find which
one is a dropdown, and name it in your spec.

## Numbers

| Value | Control |
|---|---|
| Dimension, position, angle, count | shared scrub field, unit outside |
| Soft value judged by eye (opacity, exposure, strength) | scrub field with range; a slider may be added |
| A few standard values (thickness 16 / 18 / 22) | values come from the catalogue; show as segments or dropdown, not free typing, if the material allows only these |

Typing previews, Enter commits, Escape restores. An out-of-range value is clamped and says why.

## Actions

| Need | Control |
|---|---|
| The main action of the surface | one primary button, verb label ("Render", "Create cabinet") |
| Secondary action | plain button |
| Frequent icon action | icon button, at least 24×24, with tooltip and key |
| Tool with variants | split button: main face runs the last one, arrow opens the list |
| Rare action | command palette or a "…" menu |
| Destructive | labelled, placed last, apart from frequent buttons |

A button never cycles through hidden states. A button that opens a window ends its label with "…".

## Groups and hiding

| Need | Control |
|---|---|
| Several groups of fields, all used in one task | captions in one scrolling column |
| Groups used in different tasks | tabs or the inspector's category strip |
| Rare settings | collapsed section "Advanced", with a mark if something inside differs from default |
| Settings that belong to one option | appear in the same place, disabled with a reason rather than vanishing |

Do not nest collapsed sections more than one level. Do not put tabs inside tabs.

## Lists of items (holes, lights, parts)

One item per row: name, the one or two numbers that tell items apart, visibility/delete icons.
Selecting a row highlights the item in the model, and the reverse. More numbers: open one card for
the selected item instead of repeating fields in every row. Add button at the top of the group.
An empty list says what it is for and offers the add button.
