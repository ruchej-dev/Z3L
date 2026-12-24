# 0397. GPU use and `cargo xtask ci` are serialized across processes by lock files

- Status: Accepted; point 3 (the whole-gate `z3l-ci.lock`) is superseded by ADR 0399 (I12)
- Date: 2026-12-22

## Context

Y62 serialized GPU tests inside one test binary by sharing one device and holding a process-local
mutex, but separate test binaries, examples, the application and its command-line renderer, and
concurrent `cargo xtask ci` runs in different worktrees still touched the GPU at the same time. On
the owner's machine that recurred as a driver hang with `NVRM ... GSP alloc failed`,
`ctxBufPoolReserve` and an RC watchdog reset, and the previous session hung the computer again
during parallel GPU tests and `ci`. The machine needs one GPU-using process and one `ci` run at a
time without adding an async runtime or a timeout that silently lets a second process through.

## Decision

1. **One process-lifetime GPU lock file.** `testkit::gpu_lock()` opens
   `std::env::temp_dir()/z3l-gpu-test.lock`, takes an exclusive lock with `std::fs::File::lock`
   (MSRV 1.95) and stores the open `File` in a `OnceLock` for the life of the process. A `try_lock`
   probe prints one sentence naming the lock file before the blocking `lock`, so contention is
   visible and waits instead of deadlocking or timing out. The lock is never manually dropped: the
   operating system releases it when the process exits or unwinds, so it is panic-safe, and a
   second call in the same process reuses the stored file rather than locking against itself.
2. **Only test processes take the lock; product paths never wait on it (I10, corrected by I11).**
   `crates/final/src/device_tests.rs` and `crates/render/src/lib.rs` take it in `gpu_device()`,
   `crates/final/examples/train_denoiser.rs` in its device helper, the shell's `#[cfg(test)]`
   `app/src/preview.rs::render_state()`, `app/src/ui_shots.rs::render_state()` and the `#[cfg(test)]`
   branch of `app/src/cli/render.rs::device()`. A test build of the CLI renderer and ui-shots
   therefore serialize across test binaries, while an interactive editor/catalogue window, the
   non-test preview device path (`app/src/preview.rs::create_render_state()`) and the product
   `z3l render` command take no lock at all. I11 removed the window-startup lock in
   `app/src/main.rs` and reduced `app/src/gpu_lock.rs` to a `#[cfg(test)]` delegate to `testkit`
   that the product binary does not compile: a product launch and product CLI can never block on
   `/tmp/z3l-gpu-test.lock`, even while a test holds it. The render
   crate's `noop_device()` deliberately does not take the lock: its NOOP backend never touches a
   GPU and locking it would hold the GPU lock through ordinary non-GPU render tests.
3. **A separate lock for the whole gate.** `xtask/src/main.rs::run_ci` takes an exclusive
   `std::env::temp_dir()/z3l-ci.lock` before the first cargo step and holds the `File` until the
   command returns. It is a different file from the GPU lock because `ci` spawns test processes that
   themselves take the GPU lock; sharing one file would deadlock the gate against its own tests.
   Contention prints `ci: waiting for another process to release ...` before blocking, and drop,
   panic unwind or process exit releases it.

## Consequences

- GPU test binaries and test-build headless renderers/shot generators no longer overlap on the GPU;
  a second test process waits with one readable sentence until the first exits. Product paths (an
  interactive editor or catalogue window, `z3l render`, a product preview) are not serialized by
  this lock and never wait on a test process.
- Two `cargo xtask ci` runs in different worktrees serialize; the second waits on the CI lock and
  then runs the whole gate. The lock has no timeout and no stale-lock reclaim because the operating
  system releases a file lock when its holder dies.
- The GPU lock is process-lifetime by design: once a process touches a device it keeps the lock
  until exit, even if its later tests do not use the GPU. This is the cost of the `OnceLock`
  contract and the guarantee that nested device creation cannot deadlock.
- Tests: `testkit::tests::the_gpu_lock_serializes_two_processes_and_is_released_when_the_holder_exits`,
  `xtask::tests::the_ci_lock_serializes_two_processes_and_is_released_when_the_holder_exits` and
  `xtask::tests::the_ci_run_takes_the_ci_lock_and_every_test_gpu_device_creator_takes_the_gpu_lock`
  and `app/tests/gpu_lock_launch.rs::an_ordinary_product_command_does_not_wait_on_the_test_gpu_lock`
  prove acquisition/release across two processes, that test device creators are wired, and that a
  product command finishes promptly while another process holds the lock.
- `docs/performance.md` §1.16 records the mechanism and its contention behaviour.
