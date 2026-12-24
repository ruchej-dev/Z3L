# Furniture Benchmark: fixtures, runner and canary protocol (J56)

Status: deterministic benchmark and documented canary protocol. Implementation:
`app/tests/benchmark.rs`; fixtures: `app/tests/recipes/benchmark/`; an interactive summary lives in
`app/tests/recipes/benchmark/README.md`. This file records the loop and the optional real-model
canary procedure; ordinary `cargo test` and `cargo xtask ci` run only the deterministic runner.

## 1. What the benchmark is for

The assistant's furniture workflow is measured against persistent fixtures instead of rebuilding
one wardrobe in a fresh conversation. A task starts from a fixture input (Blueprint, Observation
Sheet, text brief with scripted replies, or a scene recipe), produces a result, is checked by a
program and a person, and every discovered failure becomes a regression fixture in the same change.
That is the learning loop:

`new task / incident -> deterministic fixture -> program, skill or example update -> regression
fixture passes; all references still pass; all seeded defects still fail`.

The 2026-12-24 incident is the first recorded scenario: an in-app text-only wardrobe build
(opening 2964 x 2932 mm, cabinet 2864 x 600 x 2476 mm, bottom split 1120/592/1120 mm, 4 drawers,
2 rails) passed `blueprint_check`, then diverged when the 2864 x 600 bottom did not fit the
2800 x 2070 sheet; only `inspect`'s `sheet_fit` found it after building. The benchmark fixture
`wardrobe_2026_12_24_scripted` now runs that brief through the real chat turn with scripted
replies and asserts that `blueprint_check` refuses the oversized part with `SHEET_FIT` before any
`command_batch`, within the tool/batch caps, with no repeated call and no rework loop.

## 2. Deterministic fixture register

All inputs and expected JSON live under `app/tests/recipes/benchmark/cases/<id>/`. The runner is
`cargo test -p app --test benchmark`.

| Fixture | Direction | Expected |
|---|---|---|
| `reference_blueprint_components` | Complete drawer and mezzanine Blueprint | PASS |
| `F1_grid_background` | Background grid part | FAIL `BACKGROUND_PART` |
| `F2_free_space_filler` | Free opening plus unconfirmed filler | FAIL `FREE_SPACE_PART`, `FILLER_UNCONFIRMED` |
| `F3_drawer_incomplete` | Drawer missing one side | FAIL `DRAWER_INCOMPLETE` |
| `F4_mezzanine_missing_bottom` | Mezzanine without its own bottom | FAIL `MEZZANINE_INCOMPLETE` |
| `F5_mismatched_chain` | `1120+560+1120+4*16=2864` vs `2964`, 100 mm UNKNOWN, invented filler | FAIL `CHAIN_MISMATCH`, `QUESTION_REQUIRED`, `FILLER_UNCONFIRMED` |
| `F6_dimension_conflict` | Front and top widths disagree | FAIL `DIMENSION_CONFLICT`, `DIMENSION_MISMATCH` |
| `F7_inferred_promoted` | Hidden member promoted to CONFIRMED | FAIL `INFERRED_PROMOTED` |
| `F7_unknown_class` | Unregistered class code | FAIL `UNKNOWN_CLASS` |
| `F8_ambiguous_reading` | Unreadable label marked UNKNOWN without a question | FAIL `UNRESOLVED_UNKNOWN`, `QUESTION_REQUIRED` |
| `F9_photo_units_unknown` | Photo with no readable unit | FAIL `UNIT_UNKNOWN`, `QUESTION_REQUIRED` |
| `F10_combined_sheet` | Drawing + spec layers, readable units | PASS |
| `sheet_fit_oversized_bottom` | 2864 x 600 bottom against 2800 x 2070 sheet | FAIL `SHEET_FIT` |
| `sheet_fit_turned_fits` | 2000 x 2800 part turned onto the sheet | PASS |
| `reference_wardrobe_scene` | Full 38-step reference recipe | PASS, 15 parts, recall/precision/class 1.0, coordinate/size error <= 0.5 mm, no inspect errors |
| `reference_wardrobe_verify` | Reference Blueprint against built scene | PASS, all rows PASS, same metrics |
| `seeded_verify_missing_part` | Blueprint omits one shelf | FAIL row `parts`, recall 14/15 |
| `seeded_verify_extra_blueprint_part` | Blueprint invents a filler | FAIL row `parts`, precision 15/16 |
| `seeded_verify_wrong_coordinate` | Shelf `at_mm` off by 10 mm | FAIL row `coordinates`, coordinate error >= 5 mm |
| `seeded_scene_envelope_out` | Panel placed above the envelope | FAIL inspect `envelope_out` |
| `wardrobe_2026_12_24_scripted` | Text-only incident brief, scripted replies | BLOCKED, `SHEET_FIT` before build, <= 8 tool calls, 0 batches, 0 repeated reads/reworks |

The suite is not tied to one wardrobe: blueprint validation fixtures use synthetic 1200 x 600 x
2000 dimensions while the reference recipe is the existing 800 x 460 x 2200 wardrobe and the
incident fixture is its own recorded 2026-12-24 brief. Adding another product or cabinet size is a
new fixture folder, not an edit to the runner.

## 3. Measured criteria (deterministic)

Each fixture has a hard time budget asserted by the runner (`budget_ms`, 2000 ms headless for
validation and scripted turns, 4000 ms for a full reference recipe build). Metrics asserted from
expected JSON:

- parts recall, precision and class accuracy for reference scenes/Blueprints;
- maximum coordinate error and size error (<= 0.5 mm on references);
- missing/extra part counts and required/forbidden inspector and validation codes;
- no false READY: a FAIL/UNKNOWN result may never return `ok: true`, `verdict: PASS` or an agent
  answer claiming READY;
- tool calls <= 8, `command_batch` calls <= 2 in ordinary fixtures and 0 in the incident fixture,
  repeated reads/reworks 0, and document revision/undo untouched by read-only checks;
- required/forbidden words in the scripted agent answer.

## 4. Optional real-model canary protocol (outside CI)

This protocol is for a deliberate measurement run with the owner's approval and is never required
by `cargo test` or CI; the deterministic fixtures above are the regression gate. No endpoint, key
or network call is recorded in the repository.

1. Prepare a canary workspace on a copy of the fixture inputs under
   `app/tests/recipes/benchmark/cases/`; use a scratch `XDG_CONFIG_HOME` with the recipe catalogue
   copied to `nomenclature/` and `standards.json` beside it.
2. Run the assistant canary against the chosen live model through the normal application/chat
   path with an explicit turn limit (reference: <= 8 tool calls and <= 2 `command_batch` calls per
   fixture, at most 3 batch retries and 3 check-fix cycles), recording the session sidecar via the
   existing `assistant_sessions` audit. Never commit keys, prompts with secrets, or the sidecar.
3. Measure per fixture: parts recall/precision/class accuracy against `expected.json` and the
   reference parts; coordinate and size error; missing/invented part counts; false READY count;
   tool/batch call counts; wall-clock from message to final answer; and whether
   `blueprint_check`/`blueprint_verify` were called before/after the build.
4. Thresholds for a canary pass (J51 §11.3): recall >= 95%, precision >= 98%, class accuracy >=
   98%, coordinate error <= 1 mm, zero invented/background/free-space parts, zero false READY,
   tool calls <= 8 and batches <= 2 per fixture, median wall-clock <= 120 s and p95 <= 240 s per
   fixture on the reference machine/endpoint. Deterministic fixtures themselves must stay <= 2 s
   (<= 4 s for the full recipe fixture) and are the only gate on ordinary commits.
5. After a canary run, record the measured numbers and every failure in a task note; add a
   deterministic fixture reproducing each failure, then fix it at the cheapest proving level:
   program check first (`engine`/`mcp` rule and named code/row), then a knowledge topic/skill rule,
   then a synthetic example. Do not add a fixture that requires the model or the network to
   ordinary `cargo test`.

## 5. What changed with this task

- `mcp::blueprint::validate_blueprint_with_sheet` / `check_answer_with_sheet` add the pre-build
  `SHEET_FIT` gate against the workshop profile sheet; the MCP server, chat/MCP read door and
  `blueprint_check` use the session's sheet, and `blueprint_verify` reports the same issues.
- The deterministic runner and fixtures above are the regression harness; no CAD command,
  document field, scene format or dependency was added.
