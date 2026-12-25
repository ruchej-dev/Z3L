---
name: test-strategy
description: "Choose the smallest meaningful Z3L test and final gate: focused Rust model/kernel/engine/UI regression, RawInput headless UI and offscreen shots, fast final-render tests versus opt-in heavy GPU and performance probes. Use before changing code, fixing a failing test, adding a feature or reporting verification."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: tests
---

# Test one claim before propagating it

## 1. Select the narrow gate

1. Read AGENTS.md §§1.5, 4.7 and 6, the current task's Done clauses, map row and existing tests.
   One Done clause needs a proof; reuse a fixture/test harness rather than copying one.
2. Settle the type, units, bounds and expected refusal first. Add one failing regression for a
   reproduced bug; do not change unrelated tests, delete assertions, weaken a threshold or add
   `#[ignore]` to get green (GPU-device tests are the deliberate opt-in exception below). If the
   owner has not chosen the intended behavior, ask first.
3. Test the smallest new decision before touching callers. Use the Cargo package name (app, not
   the z3l binary's name). Run and inspect the exit status *and actual number of tests*, not just
   cargo's success; a filter matching zero tests does not prove a feature.

| Claim | First evidence |
|---|---|
| Document/unit/refusal | model or units tests: typed refusal, hostile inputs, model/wire round trip |
| Kernel shape/cache | param real TruckKernel test + measured box/volume; mesh rebuild vs unchanged reuse |
| Command/undo | engine tests: exactly intended mutation, no writes on refusal, one undo/redo |
| Export contract | export tests: rows, units, deterministic goldens; workshop-output |
| UI gesture/layout/dispatch | ui or app RawInput test, before/after audit; see ui-design/design-operation |
| Color, pixels, shadow or render | visual-render-check; final/render tests and small actual images |
| Speed/memory | docs/performance.md: relevant counters and opt-in timing probe on same fixture/profile |

```sh
cargo test -p <crate> --lib --tests
cargo clippy -p <crate> --all-targets -- -D warnings
# For shell tests, use a known test name from app/src:
cargo test -p app --bin z3l <test_name> -- --nocapture
```

The placeholders are not commands to paste verbatim. Check the target exists. Use focused tests
and inspect direct callers after the smallest signature compiles; proceed only after success.

## 2. UI: distinguish logic from pixels

- Start with headless egui RawInput and the established test module, e.g.
  `app/src/frame_tests.rs` or `crates/ui/src/editor/tests.rs`. Assert control, real dispatch id,
  enabled/refused path, cancel, document revision/undo count, view-state separation.
- Read ui-design's audit before and after each surface edit; the UI rules gate checks source owners
  and theme ink, not usability. For visual properties use offscreen screenshots or a live run.
- Specific opt-in examples from `app/src/ui_shots.rs` (require adapter):

```sh
cargo test -p app --bin z3l the_camera_card_is_painted_offscreen_in_both_themes -- --ignored --nocapture
cargo test -p app --bin z3l the_build_marker_and_about_page_are_painted_offscreen_in_both_themes -- --ignored --nocapture
```

Open the generated target/ui-shots PNGs, compare states and both themes, and state what was inspected.
A green test alone cannot establish geometry, pixel or interaction quality.

## 3. GPU: do not run the expensive tier blindly

Current source: `crates/final/src/device_tests.rs`; measured split in `docs/performance.md` §1.10
(Y56). Since I12 every test that creates a wgpu device or draws a GPU frame is opt-in
`#[ignore]` (final, render and the shell preview/render/ui-shots/CLI suites); ordinary
`cargo test` and the CPU ci steps open no GPU device and run only CPU/parser/BVH/geometry tests.
Owner 2026-12-25 (ADR 0417): GPU tests are paused while `GPU_TESTS_PAUSED = true` in
`xtask/src/main.rs` — `cargo xtask ci` (full, changed, fallback, `--gpu`) and `cargo xtask
test-gpu` select and run no GPU suite and print `GPU tests: skipped (paused)`. The three
render-place preview tests that used to run without `#[ignore]` are also ignored with
`"GPU tests paused (owner, 2026-12-25)"`. Report GPU checks as paused/unverified, not rendered
successfully, and keep the heavy ignored cases intact.

```sh
# prints GPU tests: skipped (paused) until GPU_TESTS_PAUSED is turned off
cargo xtask test-gpu
# one crate's opt-in GPU tests, only after the pause is lifted
cargo test -p final --lib -- --ignored --nocapture
# just the affected named ignored test, only after the pause is lifted
cargo test -p final --lib <test_name> -- --ignored --nocapture
```

Use the GPU suite for tracer/shader, photon map, reservoir, denoiser, spectral, bench/reference
changes; read visual-render-check. Inspect stdout for skips. Never refresh reference images merely
to silence differences. A missing GPU is an explicit limitation, not a reason to waive the gate.
For performance claims, select the exact probe from docs/performance.md, use the same scene,
build profile, machine and settings before/after, capture counters/timing, and separate missing
private scene data from measured results. Do not run every ignored shell/GPU probe routinely.

## 4. Gate by context and documentation

Once narrow tests pass, finish with the gate that matches the context, not a guessed replacement:
in a stream or on a merge to `dev` use the task-scoped `cargo xtask ci --changed` (alias
`check-changed`). It diffs the changed paths against the plan base or merge-base plus untracked
files, maps them through `cargo metadata` to changed packages and reverse dependents, runs fmt
always, clippy/tests for affected packages, meta gates only for matching paths, prints selected
and skipped steps, and falls back to full coverage above ~60% or for foundation/global/unknown
paths. `--dry-run` prints the plan without running. GPU suites are paused by `GPU_TESTS_PAUSED =
true` (ADR 0417): the changed and full gates and `cargo xtask test-gpu` select/run no GPU suite
and print `GPU tests: skipped (paused)`; the selection code remains for a one-constant resume.
Heavy `cargo xtask ci` runs (full and `--changed`, not `--dry-run`) serialize across worktrees on
`std::env::temp_dir()/z3l-ci.lock`, printing one waiting line when busy; fast package checks take
no lock, and GPU test processes still take the shared GPU lock. The full `cargo xtask ci` runs
only before a merge to `main` or before a push, or manually/when root/global/foundation files
change as needed — never on every merge to `dev` or every commit. The source is
`xtask/src/main.rs` (`CI_STEPS`, `GPU_SUITES`, `GPU_TESTS_PAUSED`, `plan_changed`, `run_ci_changed`,
`run_ci_full`). The full order:
fmt check → clippy workspace/all targets (-D warnings) → workspace lib/tests (not all doctests)
→ state-contract doctest → layers → ui-rules → plan → docs → wiki → skills → kb → GPU step
(skipped while paused). It stops at the first failure. Fix that reason; rerun the narrow relevant check, then the
gate. Regenerate the index with `cargo xtask kb --write` when needed. A post-green commit touching
only plan files needs the plan gate per AGENTS.md §1.5, not another gate.

## Done report

For every claim record: exact command, pass/fail/skip/not run, test count, artifacts (if visual),
and unresolved gap. If a partial snapshot lacks Cargo.toml, fixtures, GPU or toolchain, do not
manufacture a green log; report what is missing and the exact command to run in the full checkout.
