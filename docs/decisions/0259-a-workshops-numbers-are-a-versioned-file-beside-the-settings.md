# 0259. A workshop's numbers are a versioned file beside the settings, and a number outside its range is refused

- Status: Accepted; adds `model::Standards`, `model::STANDARDS_VERSION`, the range constants and
  `app/src/settings_store.rs`'s `StandardsStore`, and seeds every session's `WorkshopProfile` from it
- Date: 2026-11-27

## Context

The numbers a workshop builds by — the clearance around a shelf, the gap between two fronts, the
drop of a hanging rail, the sheet a part is cut from — are `model::WorkshopProfile`'s fields, and
`engine::Session` already carries one and passes it to all seven inspector findings (ADR 0191). What
the tree lacks is a home for the value: the field is seeded from `WorkshopProfile::default()` in both
session constructors, so every shop is measured by the record's 2 mm and 2800 x 2070 mm whatever it
actually builds by, and the acceptance recipe carries those numbers as literals.

The owner was asked where the file lives (the entry is in `plan/questions.md`) and answered on
2026-11-27: **a versioned `standards.json` beside the workspace settings**, with its own schema
version, read and written through the atomic writer the settings already use.

## Decision

**One file, `standards.json`, in the application's config directory beside `settings.json`, written
by the workshop and read by the build.**

- **Its own file and its own version.** `model::STANDARDS_VERSION` is not `ui::settings::SETTINGS_VERSION`:
  the numbers a shop builds by do not change when the interface does, and a bump of one must not
  invalidate the other. A version this build does not read is one sentence naming both versions
  (ADR 0096 — before `1.0` there is no migration; the schema bump deletes the old reader).
- **The value is a model type, the I/O is the shell's.** `model::Standards { version, profile }` reads
  and writes itself as text and holds no path and no file; `StandardsStore` names the file, loads it,
  and saves through the same `write_atomically` as the settings.
- **A number outside its range is a refusal, not a clamp.** `Settings` clamps a `ui_scale` of 900
  because a window must still open; a shelf gap of 200 mm is not a workshop's number, and clamping it
  would measure the shop by a reveal it never typed. `Standards::read_json` answers
  `OutOfRange { field, value, min, max }`, the shell shows the sentence and keeps the record's
  numbers, and the status bar names the field to fix.
- **Every range is a written constant with a reason**: a gap, tolerance or clearance is 0 to 100 mm
  (`MAX_GAP`), a rail's drop 0 to a metre (`MAX_RAIL_DROP`), a sheet side 100 mm to ten metres
  (`MIN_SHEET_SIDE`, `MAX_SHEET_SIDE`). Both ends are accepted; the ends are the test.
- **The first run writes the file once.** A shop that has never stated its numbers has no way to
  learn that they are a file at all, so the shell writes `standards.json` with the record's numbers
  when the file is absent — and never touches an existing one, even one this build refused, because
  the file is the shop's typing.
- **Every session is seeded from the value the shell read at start**: the first document, a new tab
  and a scene opened from disk alike. The profile stays session state and never enters the scene
  file, so a scene written in one shop and opened in another is measured by the shop that opened it.

## Consequences

- A workshop states its gaps and its sheet once, by editing one JSON file, and the inspector measures
  by them; until the card that edits the same file arrives (J12), the file is the only place.
- The numbers the plan's entry lists but no rule reads are not added: a board's thickness is the
  material record's line (O22), the shelf pitch is what `fill_row` derives, drill distances are O11's
  typed tables, and a maximum span has no finding yet. A field exists when a rule reads it.
- The scene's overlay lap is still `project::SceneSettings`' number and `DEFAULT_OVERLAY_LAP`'s
  fallback: its home is this file, but the flip touches the project layer and the new-scene path, and
  it keeps its own step in `plan/debt.md`.
- `cargo xtask ci` covers the value's own tests, the store's notices and the shell's seeding; a shop's
  file is one more thing a format change has to name in `CHANGELOG.md` (§6.3).
