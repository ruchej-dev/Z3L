# 0417. GPU tests are paused and heavy `cargo xtask ci` is serialized by a lock file

- Status: Accepted; amends [0399](0399-task-scoped-changed-gate-and-opt-in-gpu-tests.md)
- Date: 2026-12-25

## Context

Parallel foundation tasks on 2026-12-25 made several worktrees run the full fallback gate at the
same time. The concurrent CPU/memory load slowed builds and tests, the GPU suites competed for the
one GPU, and progressive-preview timing tests flaked under the contention. The owner asked to pause
all GPU tests for now and to serialize the heavy gate across worktrees again.

## Decision

- **GPU tests paused.** `xtask/src/main.rs` carries `GPU_TESTS_PAUSED: bool = true`. While it is
  true, `cargo xtask ci` (full, `--changed`, fallback and `--gpu`), `check-changed` and
  `cargo xtask test-gpu` never select or run a GPU suite and print `GPU tests: skipped (paused)`.
  The conditional suite-selection code is kept behind the constant, so restoring GPU runs is a
  one-constant change. All real GPU tests remain `#[ignore]`; the three non-ignored preview tests
  in `app/src/render_place.rs` that called `render_state()` are now
  `#[ignore = "GPU tests paused (owner, 2026-12-25)"]`.
- **Heavy gate serialized.** `cargo xtask ci` and `cargo xtask ci --changed` (not `--dry-run`)
  open `std::env::temp_dir()/z3l-ci.lock` and take an exclusive `File::try_lock`/`File::lock` for
  the whole run. On contention they print one line,
  `ci: another worktree is running the gate; waiting for <path>`, and wait; the operating system
  releases the file on completion, panic unwind or process exit. The task-scoped path selection,
  fallback and meta gates keep the rules of ADR 0399.
- **Scope.** Fast `cargo test -p ...`, `cargo clippy -p ...` and plan commands do not take the
  ci lock. The test-process GPU lock (`z3l-gpu-test.lock`, ADR 0397) remains separate.

## Consequences

- Parallel worktrees edit and run fast checks freely, while two heavy gates queue instead of
  overloading the machine or fighting over the GPU.
- GPU rendering changes are verified with CPU tests and code review until `GPU_TESTS_PAUSED` is
  flipped back; visual GPU evidence is explicitly reported as paused.
- Two preview tests that previously slipped into ordinary `cargo test --workspace` runs are now
  ignored, so ordinary tests open no GPU device.
