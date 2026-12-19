# 0318. An upgradable workshop library opens the materials window at start, and the list is a bounded scroll

- Status: Superseded by 0325; amends 0306 (presentation of the offer) and 0317 (material window layout)
- Date: 2026-12-18

## Context

The owner's report after U197: the workshop library on disk is schema 5, so the shell started over a
refusal sentence in the status bar while the material window stayed closed; inside the window the
standard material list felt unscrollable and the column layout overflowed with long record names
and folders. The schema-5 upgrade path itself already existed and kept the old bytes as
`library.json.v5.bak`, but the person met its raw sentence before meeting the choice.

## Decision

- **An upgradable workshop refusal opens the material window itself.** At the start, and when the
  watcher meets such a file, the shell opens the window on an upgrade banner: a heading, one sentence
  naming the file, both schema numbers and the backup sibling, and the two explicit buttons
  *Upgrade library* and *Keep the standard set*. The status bar is not given the raw store refusal.
  A refusal this build cannot convert stays an ordinary status-bar sentence. Nothing upgrades until
  the person presses the button, so ADR 0306's explicit-upgrade rule is unchanged.
- **The list column is one bounded scroll.** Its actions, search field and count stay fixed above a
  `ScrollArea` that fills the remaining column height (`auto_shrink([false, false])`), reaches every
  standard, workspace, scene and connected external record, and keeps its offset. The editor header
  (name, folder, id, preview and Save/Reset) stays fixed above a second, independent bounded field
  scroll, which stays scrollable even for a read-only record because the disabled scope sits inside
  the scroll.
- **Long values are truncated or wrapped, never allowed to widen the surface.** A record row gives
  the name a measured cell between its chip and its right-aligned number, truncates it with an
  ellipsis and shows the full name in the tooltip; library and folder headers truncate inside the
  list column and keep their full text on hover; picture paths and named-by lists truncate. The
  window's minimum size is 720 × 640 points, measured so the preview, Save/Reset, the first field
  row and both scrolls fit in English and Russian.

## Consequences

- A schema-5 workshop library opens the material window at start with a readable offer; pressing
  *Upgrade library* writes schema 6 and keeps the old file as `library.json.v5.bak`, and declining
  writes nothing.
- All 54 standard records are reachable by wheel or scroll bar and can be selected; the list and the
  field column remember independent scroll positions.
- A long record name or folder is readable on hover and never overlaps the record number or leaves
  the window.
- The raw store refusal remains the error sentence for logs and for files no upgrade can convert.

## Related

- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — the explicit upgrade and its
  kept backup, whose offer presentation this amends.
- [0317](0317-a-material-saves-explicitly-and-standard-records-are-overridden.md) — the material
  window's explicit Save/Reset, folders, chips and preview view.
- [0251](0251-a-material-is-edited-in-a-window-of-its-own.md) — the material window as a chrome
  window over the work.
