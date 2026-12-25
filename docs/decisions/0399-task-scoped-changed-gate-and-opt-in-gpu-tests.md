# 0399. A task-scoped changed gate, and GPU tests are opt-in

- Status: Accepted; GPU step paused and global ci lock restored by [0417](0417-gpu-tests-paused-and-heavy-ci-serialized-by-a-lock-file.md)
- Date: 2026-12-23

## Context

After I10/I11 the GPU lock was safe for test processes and product paths never waited on it, but
ordinary `cargo test --workspace` still ran every fast GPU test, and every `cargo xtask ci` ran the
whole workspace under one global `z3l-ci.lock`. The owner asked for task-scoped testing: run the
tests a change can affect, move GPU tests out of ordinary runs, and reserve the full gate for
merges to `main` and pushes. GPU work is slow and exclusive on this machine; CPU gates should not
serialize against each other.

## Decision

1. **Every GPU test is opt-in `#[ignore]`.** Tests in `crates/final/src/device_tests.rs`,
   `crates/render/src/lib.rs`, `app/src/preview.rs`, `app/src/render_place.rs`,
   `app/src/material_preview.rs`, `app/src/document.rs`, `app/src/cli/material.rs`,
   `app/src/cli/viewport.rs`, `app/src/cli/render.rs` and `app/src/ui_shots.rs` that create a
   wgpu device or draw a GPU frame carry `#[ignore = "needs a GPU adapter; opt-in via `cargo
   xtask test-gpu`"]` (I12). CPU/parser, BVH, geometry, command and headless RawInput tests remain
   ordinary and never open a device. `crates/final/src/device_tests.rs` keeps the WGSL parser test
   ordinary; all device tests, fast and heavy, run only with `--ignored`.
2. **Dedicated GPU suites.** `xtask/src/main.rs` declares `GPU_SUITES`: `final` (`cargo test -p
   final --lib -- --ignored`), `render` (`cargo test -p render --lib -- --ignored`) and `app`
   (`cargo test -p app --bin z3l -- --ignored`). `cargo xtask test-gpu` runs all three explicitly.
   `cargo xtask ci --gpu` forces them. Otherwise the GPU step runs only when a changed path is
   render/graphics: `crates/final`, `crates/render`, `crates/scene`, `crates/materials`, any
   `.wgsl`, render/preview/scene-build/camera/render-gizmo paths in `app/src` and
   `crates/ui/src/{render_page,camera_card,light_card,material_window}.rs`. It prints `GPU tests:
   skipped (no render/graphics changes)` or `GPU tests: running (<suites>) — <reason>`. Only test
   processes created by these suites take `testkit::gpu_lock()`; no xtask-level GPU lock is held
   across child cargo processes.
3. **Task-scoped changed gate.** `cargo xtask ci --changed` (alias `cargo xtask check-changed`)
   collects git diff versus the base plus untracked files: the plan `STATE: base` in the primary
   checkout, or `merge-base(HEAD, dev)` in a `stream/*` worktree. `cargo metadata --no-deps`
   maps paths to workspace packages; reverse dependencies form the affected closure. It always
   runs `cargo fmt --all --check`, clippy and tests only for affected packages (plus the
   `state-contract` doctest when affected), and meta gates only for matching paths: `layers` for
   package paths, `ui-rules` for `crates/ui/` and `app/`, `plan` + `kb` for `plan/`, `docs` +
   `kb` for docs/decisions, `wiki` for `docs/wiki`, `skills` + `kb` for `.pi/` and `AGENTS.md`,
   `kb` where the index can change. It prints selected/changed/affected packages and every skipped
   gate with its reason. `--dry-run` prints the selection without running commands.
4. **Full fallback.** A changed gate falls back to full workspace coverage (and every GPU suite)
   when more than about 60% of workspace packages are affected, a foundation crate
   (`units`, `geom`, `kernel`, `model`, `param`, `mesh`, `engine`, `project`) changes, a global
   file (`Cargo.toml`, `Cargo.lock`, `rust-toolchain*`, `.cargo/`, `vendor/`) changes, an unknown
   path changes, or the base cannot be resolved.
5. **Full gate rarely, no global CI lock.** `cargo xtask ci` runs the full CPU steps and all meta
   gates; its GPU step follows the same changed-path/`--gpu` rule. It belongs to a merge into
   `main`, a push, or a manual/foundation check, not to every stream task or merge to `dev`.
   The global `z3l-ci.lock` is removed: CPU-only gates of different worktrees run in parallel.
   The inter-process GPU lock of ADR 0397 stays for GPU test processes.

## Consequences

- Ordinary `cargo test` and the CPU steps of `cargo xtask ci` open no GPU device. GPU tests run
  explicitly with `cargo xtask test-gpu`, with `--gpu`, or automatically when render/graphics
  paths changed.
- A small task runs only its affected packages, tests and relevant meta gates; a broad/foundation
  change degrades to full coverage automatically and states why.
- CPU gates no longer wait on each other; concurrent GPU test processes still serialize on
  `temp_dir()/z3l-gpu-test.lock`.
- Tests: `xtask::tests::changed_render_paths_select_the_matching_gpu_suites`,
  `assistant_text_and_catalogue_paths_reach_their_mapped_packages`,
  `meta_only_paths_run_only_meta_gates`, `foundation_and_global_manifests_fall_back_to_full_coverage`,
  `more_than_sixty_percent_of_the_workspace_falls_back_to_full`,
  `gpu_status_lines_name_skipped_and_running_clearly`, `forced_gpu_and_dry_run_args_are_accepted`,
  `the_ci_run_takes_no_global_lock_and_every_test_gpu_device_creator_takes_the_gpu_lock`; the
  device tests in `final`, `render` and `app` are `#[ignore]` and verified by the GPU step.
