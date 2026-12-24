---
name: debugging-runbook
description: "Reproduce and isolate a Z3L bug before fixing it: collect running build/version, platform and z3l.log, read-only scene validation, diagnostics, queries and inspect, reproduce with a smallest recipe, distinguish document, kernel, catalogue, renderer and UI problems, preserve evidence and run focused regression tests. Use for crashes, refusals, incorrect geometry, missing objects, editor/render disagreements or slow operations."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: debugging
---

# Reproduce, isolate, fix one cause, prove the result

## 1. Preserve evidence first

1. Ask for expected vs actual behavior, the smallest steps, OS, scene and the **running** build.
   Capture the build from the window header/About or the same binary's `z3l --version`; do not
   infer the running commit from git HEAD. Check `app/src/build_info.rs` (line, short) and
   `app/src/header.rs`. Note the input scene path/revision and affected node ids.
2. Copy the file to scratch (and relevant catalogue/workspace state if the issue needs it).
   Never overwrite the original, edit its JSON, turn off validation, reset library or delete
   suspect objects just to reproduce. Record which settings/scene/asset versions are used.
3. Preserve the existing log before reproducing; it appends across runs and is truncated over its
   size cap (4 MiB in `app/src/logging.rs`). Share only relevant lines; redact secrets/private
   paths and do not include personal scene bytes without permission.
4. For CLI stderr and full exit capture, use a fresh filename per run. In POSIX shell:

```sh
z3l --version > work/version.txt 2> work/version.err
Z3L_LOG=debug z3l validate work/copy.z3l --json > work/validate.json 2> work/validate.err
echo "exit=$?"
```

Windows: set Z3L_LOG in the current PowerShell session and use its $LASTEXITCODE after the command;
do not change global logging settings. Log levels are off/error/warn/info/debug/trace, default
debug. The logger also writes stderr; if no file can be opened, capture stderr instead.

## 2. Locate the log, not an imaginary diagnostics command

`app/src/settings_store.rs` (config_dir) and `app/src/logging.rs` own the paths:
- Windows: %APPDATA%/z3l/z3l.log
- macOS: ~/Library/Application Support/z3l/z3l.log
- Linux: absolute XDG_CONFIG_HOME/z3l/z3l.log, else ~/.config/z3l/z3l.log.

Use the actual config directory if environment differs. Lines show elapsed milliseconds, level,
target and message; they are evidence of the running session, not absolute timestamps.
Do not infer a cause solely from the last warning.

## 3. Decide which layer fails first

Read `z3l --help` and use the read-only CLI with the scene copy, checking exit codes:

```sh
z3l scene info work/copy.z3l --compact
z3l validate work/copy.z3l --json
z3l query work/copy.z3l diagnostics
z3l query work/copy.z3l tree
z3l query work/copy.z3l node --id 12 --full
z3l inspect work/copy.z3l --geometry
```

Node 12 is an example, not a real target. Discover ids via tree/nodes and query the relevant one.
Read `app/src/cli.rs`, `crates/engine/src/read.rs`, `crates/engine/src/inspect.rs` and
the map rows for only the failing feature. `validate` checks evaluated geometry; diagnostics/inspect
cover separate model and product findings. Inspect with `--product <id>` when the report concerns a specific piece. None alone proves a correct scene.

| First observed problem | Next move |
|---|---|
| Opens wrong build or refuses layout/version | Compare running version, scene info, project wire; do not hand-edit version |
| Missing node/material/invalid part | Query actual node, catalogue ids, geometry diagnostics; check lookup, not names |
| Contact/host/cutout refusal | interior-placement; read both plane ids, class and real binding |
| Invalid shape/kernel refusal | panel-geometry-feature/body-family; real measured test before UI |
| Works in headless but fails in gesture | design-operation + ui-design; check draft, dispatch id, state, cancel, undo |
| Viewport vs final image discrepancy | visual-render-check: same scene/camera/settings; `z3l viewport` vs `z3l render`; use `z3l render-info <picture>` for metadata |
| Incorrect order rows | workshop-output; check export version, unit, catalogue and manifest |
| Slow frame or operation | docs/performance.md; compare same probe/fixture/profile before/after, separate cold evaluation from repeat edit |

## 4. Reproduce the smallest failure

Use project-knowledge to find the registry, actual parameter schema and feature owner.
`z3l commands --json` / `z3l command <id>` is authoritative; worked examples exist only for some
ids. For a minimal document edit follow headless-recipe-workflow:

```sh
z3l run work/copy.z3l --commands work/repro.jsonl --out work/repro.z3l --dry-run
```

Capture the exact failing line, error sentence, input fields/units, scene revision. A dry-run failure
writes nothing; fix the one named cause and retry. If reproduction needs a successful change,
apply to a fresh output and use `z3l scene diff work/copy.z3l work/repro.z3l --compact`.
For a render problem, keep a full frame and settings; use isolated/crop render only for diagnosis.
Do not confuse missing examples, missing GPU, stale executable or skipped tests with a code defect.
If unable to reproduce, ask for the missing scene/build/steps; do not change product logic by guess.

## 5. Fix and verify

- Read the matching map row and nearest test. Write the observed vs expected assertion first.
  Limit the change to the failing owner; don't catch an error by returning blank geometry or
  silently changing the command/class.
- Run the appropriate focused test in test-strategy and confirm the failing assertion now passes,
  no new refusal or unintended mutation. For UI follow pre/post audit; for pixels inspect output.
- Finish with `cargo xtask ci` in the complete checkout and update task notes with measured
  evidence using the task tool. A user-visible fix gets a changelog line.
- Report build, scene/reproduction, actual first failure, root cause evidence, change, actual
  tests with counts/skip status, and remaining unknowns. Keep log, recipe and result paths.
