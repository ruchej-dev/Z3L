//! The shell's test-only inter-process GPU lock helper (I10, narrowed by I11).
//!
//! The product binary does not compile or call this helper: interactive windows, the product
//! preview and the product CLI never wait on the test GPU lock. Test builds of the shell delegate
//! to `testkit::gpu_lock()`, so the whole test process shares one `OnceLock` and one open lock file.
//!
//! Changes when: the shared GPU lock file name or its contention message changes.

/// In a test build the shell shares `testkit`'s one process-wide lock helper.
#[cfg(test)]
pub(crate) fn gpu_lock() -> Result<(), String> {
    testkit::gpu_lock().map(|_| ())
}
