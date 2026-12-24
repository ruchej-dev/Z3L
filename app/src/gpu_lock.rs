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

/// Serializes GPU tests inside one test binary while keeping the guard for the lifetime of the
/// test thread that first asks for it (Y62, I12): every test that creates a device or draws a GPU
/// frame takes it, so two tests cannot contend for the one GPU or slow a timing probe's wall clock.
///
/// A nested call on the same thread reuses the guard it already holds, so repeated
/// `render_state()`/`device()` calls inside one test cannot deadlock.
#[cfg(test)]
pub(crate) fn test_serial() {
    use std::cell::RefCell;
    use std::sync::{Mutex, MutexGuard};

    static SERIAL: Mutex<()> = Mutex::new(());
    thread_local! {
        static GPU_GUARD: RefCell<Option<MutexGuard<'static, ()>>> = const { RefCell::new(None) };
    }
    GPU_GUARD.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        }
    });
}
