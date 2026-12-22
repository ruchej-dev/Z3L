//! The shell's process-lifetime inter-process GPU lock (I10).
//!
//! The product binary cannot depend on `testkit` (it is a dev-only crate), so the non-test build
//! carries the same tiny file-lock helper here, pointing at the same shared lock path
//! `std::env::temp_dir()/z3l-gpu-test.lock`. In a test build this module delegates to
//! `testkit::gpu_lock`, so a test process has exactly one `OnceLock` and one open file descriptor
//! and cannot deadlock against a second lock helper inside itself.
//!
//! Changes when: the shared GPU lock file name or its contention message changes.

/// The path of the shared inter-process GPU lock file: `std::env::temp_dir()/z3l-gpu-test.lock`.
#[cfg(not(test))]
fn lock_path() -> std::path::PathBuf {
    std::env::temp_dir().join("z3l-gpu-test.lock")
}

/// Acquires the shared inter-process GPU lock once for the life of the process.
///
/// Contention prints one sentence and blocks until the other process exits; the operating system
/// releases the lock on exit or unwind, so no panic can strand it.
#[cfg(not(test))]
pub(crate) fn gpu_lock() -> Result<(), String> {
    use std::fs::{File, OpenOptions, TryLockError};
    use std::sync::OnceLock;

    static LOCK: OnceLock<Result<File, String>> = OnceLock::new();
    let result = LOCK.get_or_init(|| {
        let path = lock_path();
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| format!("cannot open the GPU lock {}: {error}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => {
                eprintln!("gpu-lock: another process is using the GPU; waiting for {} to be released", path.display());
                file.lock().map_err(|error| format!("cannot lock the GPU lock {}: {error}", path.display()))?;
                Ok(file)
            }
            Err(TryLockError::Error(error)) => Err(format!("cannot lock the GPU lock {}: {error}", path.display())),
        }
    });
    result.as_ref().map(|_| ()).map_err(Clone::clone)
}

/// In a test build the shell shares `testkit`'s one process-wide lock helper.
#[cfg(test)]
pub(crate) fn gpu_lock() -> Result<(), String> {
    testkit::gpu_lock().map(|_| ())
}
