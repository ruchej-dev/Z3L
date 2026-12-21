# 0317. A material saves explicitly, a standard record is overridden in the workspace, and a record has a folder

- Status: Accepted; amends 0305, 0306 and 0314 — the material library schema moves to 6
- Date: 2026-12-18

## Context

The material window wrote a settled edit 0.4 s after the last keystroke or drag. A person tuning the
EGGER H1277 record had no way to return to the numbers before the experiment, and no file backup was
kept because the window wrote through `Store::write` rather than `Store::write_keeping_backup`. The
standard library was read-only, so a standard record could only be copied to the workspace under a
new id and the embedded record could not be tuned or reset; the library list was one flat run of
records with no grouping, a decor record's chip drew only its base colour (white for a scan), and the
3D preview was a static picture even though the camera was a real scene camera.

## Decision

- **Editing is explicit.** The material window holds one draft; Save returns the record to the shell
  and Reset discards the draft, with no timer writing on its own. Choosing another record while the
  draft is dirty keeps the draft and says to Save or Reset first. The shell writes the whole
  workspace library through `Store::write_keeping_backup`, so every Save keeps the previous file as
  `library.json.bak` beside it.
- **A standard record is edited as a workspace override.** A workspace record under a standard id
  replaces that standard record in the merged catalog while the list keeps it in the standard
  library with a `*`; `Catalog::standard_record` keeps the embedded default, and Reset returns it by
  writing the workspace library without the override. A workspace record in the reserved standard
  range that names no embedded record is refused; an external library stays read-only. Picture
  resolution for an overridden standard record tries the workspace folder first and falls back to
  the embedded picture, so an untouched decor keeps working; `z3l materials set` may write an
  override too.
- **A record names its folder.** `Material` gains an optional `group` string (trimmed, at most 60
  characters; absent or blank is ungrouped). The library schema moves to 6 and `UPGRADABLE` lists
  2, 3, 4 and 5, so the explicit upgrade path keeps the old bytes as `library.json.v<schema>.bak`.
  The standard library files its records under Metal, Glass, Wood, Plastic, Laminate, Paint,
  Wallpaper and Lacquer. The window folds each library and each folder and searches by name, id
  and folder; an ungrouped record is listed under *No folder*.
- **The chip shows the decor, and follows the draft.** The shell decodes one 24 × 24 average per
  record and decor path, the list uploads it lazily and draws it tinted by the base colour; while a
  record is open its chip reads the draft's colour, decor flag and picture, so a changed material
  shows in the list before it is saved.
- **The preview camera is view state.** The window carries orbit angles and a zoom multiplier
  (`PreviewView`); a drag orbits, the wheel zooms and Reset view returns to the starting three-quarter
  camera; the shell retraces the preview from that view. The view is never document data.
- **Authoring guidance is a skill.** `.pi/skills/material-authoring/SKILL.md` holds the family
  ranges, decor measurement, channel choices and verification steps, with references for values and
  starting recipes.

## Consequences

- A workshop library of schema 2–5 upgrades explicitly to schema 6; records written before the field
  have no folder and are listed under *No folder*.
- A standard record can be tuned and saved without a copy taking a workspace id; Reset restores the
  embedded record, and documents naming that id see the change without a document revision.
- A changed material reaches the frame only on Save, never from a half-typed channel; a failed save
  leaves the draft and the file as they were and keeps the sentence in the window.
- The Preview view and folds are lost when the window closes or the app restarts; they are view
  state, not library data.

## Related

- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — the explicit upgrade path the
  schema-6 bump uses.
- [0314](0314-a-decors-fibre-axis-tells-a-direction-which-way-to-run.md) — the schema-5 bump.
- [0251](0251-a-material-is-edited-in-a-window-of-its-own.md) — the material window and its acts.
