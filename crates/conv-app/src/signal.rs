//! Ctrl-C and SIGTERM set the cancel flag; the run then stops by itself and
//! ends the check it started. A second one ends the program at once.

use std::sync::atomic::{AtomicBool, Ordering};

static CANCEL: AtomicBool = AtomicBool::new(false);

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

unsafe extern "C" {
    /// The C library's `signal`, which `std` links already. On macOS and glibc
    /// the handler stays installed and interrupted calls are restarted.
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
    /// Ends the process without running anything more of it.
    fn _exit(status: i32) -> !;
}

/// What a shell says of a program ended by Ctrl-C.
const ENDED_AT_ONCE: i32 = 130;

/// Runs inside a signal handler, so it may only do what is async-signal-safe:
/// one atomic swap and `_exit`.
extern "C" fn stop(_: i32) {
    if CANCEL.swap(true, Ordering::SeqCst) {
        // SAFETY: `_exit` is async-signal-safe and takes any number.
        unsafe { _exit(ENDED_AT_ONCE) };
    }
}

/// Installs the handler and returns the flag it sets.
pub fn cancel_on_signal() -> &'static AtomicBool {
    for signum in [SIGINT, SIGTERM] {
        // SAFETY: `stop` has the signature C expects and is async-signal-safe.
        unsafe { signal(signum, stop) };
    }
    &CANCEL
}
