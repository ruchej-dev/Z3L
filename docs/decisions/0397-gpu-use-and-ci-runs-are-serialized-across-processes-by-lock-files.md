# 0397. GPU use and `cargo xtask ci` are serialized across processes by lock files

- Status: Accepted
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
2. **Every real wgpu device creator takes the lock.** `crates/final/src/device_tests.rs` and
   `crates/render/src/lib.rs` take it in `gpu_device()`, `crates/final/examples/train_denoiser.rs`
   in its device helper, and the shell takes it in `app/src/preview.rs::create_render_state()`
   (which also covers `ui_shots` and every headless preview/viewport/material CLI), in
   `app/src/cli/render.rs::device()`, and before the editor/catalogue windows open. The shell
   cannot depend on the dev-only `testkit`, so `app/src/gpu_lock.rs` carries the same helper for the
   non-test binary and delegates to `testkit::gpu_lock()` in a test build, keeping one `OnceLock`
   per process. The render crate's `noop_device()` deliberately does not take the lock: its NOOP
   backend never touches a GPU and locking it would hold the GPU lock through ordinary non-GPU
   render tests.
3. **A separate lock for the whole gate.** `xtask/src/main.rs::run_ci` takes an exclusive
   `std::env::temp_dir()/z3l-ci.lock` before the first cargo step and holds the `File` until the
   command returns. It is a different file from the GPU lock because `ci` spawns test processes that
   themselves take the GPU lock; sharing one file would deadlock the gate against its own tests.
   Contention prints `ci: waiting for another process to release ...` before blocking, and drop,
   panic unwind or process exit releases it.

## Consequences

- A GPU test binary, `z3l render`, a headless preview and an open editor window no longer overlap on
  the GPU; a second one waits with one readable sentence until the first exits.
- Two `cargo xtask ci` runs in different worktrees serialize; the second waits on the CI lock and
  then runs the whole gate. The lock has no timeout and no stale-lock reclaim because the operating
  system releases a file lock when its holder dies.
- The GPU lock is process-lifetime by design: once a process touches a device it keeps the lock
  until exit, even if its later tests do not use the GPU. This is the cost of the `OnceLock`
  contract and the guarantee that nested device creation cannot deadlock.
- Tests: `testkit::tests::the_gpu_lock_serializes_two_processes_and_is_released_when_the_holder_exits`,
  `xtask::tests::the_ci_lock_serializes_two_processes_and_is_released_when_the_holder_exits` and
  `xtask::tests::the_ci_run_takes_the_ci_lock_and_every_gpu_device_creator_takes_the_gpu_lock`
  prove acquisition/release across two processes and that every device creator is wired.
- `docs/performance.md` §1.16 records the mechanism and its contention behaviour.
