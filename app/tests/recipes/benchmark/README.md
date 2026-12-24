# Furniture Benchmark fixtures (J56)

Deterministic, headless fixtures for the assistant's furniture learning loop. The runner is
`app/tests/benchmark.rs`; run it with:

```sh
cargo test -p app --test benchmark
```

Every fixture is a folder under `cases/<id>/` holding `input.json` and `expected.json`. The
runner reads all cases sorted by id, executes them without a network or a GPU, asserts the
expected verdict and criteria, and reports the failing fixture id. `expected.json` is the single
source of expectations: references PASS, seeded defects FAIL/BLOCKED, and no fixture may produce a
false READY.

## Input modes

| `mode` | Input | What is exercised |
|---|---|---|
| `blueprint_check` | `blueprint`, optional `sheet` | `mcp::blueprint::check_answer_with_sheet` (pre-build gate incl. `SHEET_FIT`) |
| `observation_check` | `observation` | `mcp::blueprint::validate_observation` |
| `scene_recipe` | `scene`, optional `recipe` or `steps`, `catalogue`, `product` | `engine::Session` batch on the real scene container; parts and `inspect` metrics |
| `blueprint_verify` | `blueprint` + same scene inputs | `mcp::blueprint::verify_blueprint` rows, verdict and part metrics |
| `scripted_turn` | `prompt`, `scripted_replies`, scene inputs | the real `mcp` chat `Turn` with `Scripted` replies and `MessageDoor` |

Scene paths and `recipe`/`catalogue` names are relative to `app/tests/recipes/`. The default
workshop profile is used unless `input.json` names `"sheet": {"length_mm": 2800, "width_mm": 2070}`.

`expected.json` carries `schema`, `id`, `verdict` (`PASS`, `FAIL` or `BLOCKED`), optional `parts`
for scene fixtures, and `criteria`. Criteria keys the runner understands:

- `ok`, `required_issue_codes`, `forbidden_issue_codes`
- `required_row_status`, `required_inspect_codes`, `forbidden_inspect_codes`
- `part_recall`, `part_precision`, `class_accuracy` (tolerance 1e-3)
- `max_coordinate_error_mm`, `min_coordinate_error_mm`, `max_size_error_mm`
- `max_missing_parts`, `max_extra_parts`, `max_inspect_errors`
- `max_tool_calls`, `max_batches`, `max_repeated_reads`, `max_reworks`
- `sheet_fit_before_build`, `revision_unchanged`, `no_undo_entry`
- `required_agent_words`, `forbidden_agent_words`
- `budget_ms`

An unknown criterion is a fixture error, not a silent pass.

## Coverage

The fixtures cover the J51 F1–F10 cases (grid background, free space and unconfirmed filler,
drawers, mezzanine own bottom, mismatched chain with a 100 mm `UNKNOWN` remainder, conflicting
views, inferred hidden member promotion, unknown class, ambiguous reading, photo without units and
a combined drawing/spec sheet), sheet fit in both turns, a known-good reference wardrobe scene and
Blueprint, seeded verification defects (missing part, invented part, wrong coordinate), a seeded
scene envelope defect, the 2026-12-24 text-only wardrobe scenario with scripted replies, and the
split `1120 + 592 + 1120` bottom that fits the 2800 x 2070 sheet beside the oversized 2864 x 600
bottom that fails `SHEET_FIT` with its named part and sheet (J57).

## Learning loop rule

Every new failure discovered by a real build becomes a fixture in the same change, then a fix at
the cheapest level that can prove it:

1. **Program check** — a deterministic rule in `engine`/`mcp` (validation, `inspect`,
   `blueprint_check`), with the fixture asserting the named code/row.
2. **Skill rule** — only when the fact cannot be checked programmatically; reference a knowledge
   topic id and keep the skill short.
3. **Example** — only when neither a check nor a rule is possible; use synthetic numbers.

The canary protocol for real-model runs, its metrics and thresholds, and the fixture register are
in `docs/research/furniture-benchmark-J56.md`; it never runs in ordinary `cargo test` or CI.
