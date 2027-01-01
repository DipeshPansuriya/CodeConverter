//! Stop in the middle of a long step.
//!
//! The run arms its cancel flag on its own thread, and a long loop calls
//! [`point`]. Once the flag is set, `point` unwinds to [`catch`]: nothing in
//! between has to pass a result along. Only for steps that write nothing.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    static FLAG: Cell<*const AtomicBool> = const { Cell::new(ptr::null()) };
}

/// What [`point`] unwinds with.
#[derive(Debug)]
pub struct Stopped;

/// Puts the earlier flag back, also when unwinding.
struct Restore(*const AtomicBool);

impl Drop for Restore {
    fn drop(&mut self) {
        FLAG.set(self.0);
    }
}

/// Runs `work` with `cancel` watched by every [`point`] on this thread. A flag
/// that is already set is not watched: such a run goes to its report, which
/// says that it was cancelled.
pub fn armed<T>(cancel: &AtomicBool, work: impl FnOnce() -> T) -> T {
    let flag = if cancel.load(Ordering::Relaxed) {
        ptr::null()
    } else {
        ptr::from_ref(cancel)
    };
    let _restore = Restore(FLAG.replace(flag));
    work()
}

/// From here on a stop is left to the caller: what follows writes files and
/// must end with a report.
pub fn disarm() {
    FLAG.set(ptr::null());
}

/// Unwinds with [`Stopped`] once the armed flag is set. Cheap enough for any
/// loop.
pub fn point() {
    let flag = FLAG.get();
    // SAFETY: not null only inside `armed`, which borrows the flag until it has
    // put the earlier pointer back.
    if !flag.is_null() && unsafe { (*flag).load(Ordering::Relaxed) } {
        // Not `panic_any`: the panic hook would print a message.
        resume_unwind(Box::new(Stopped));
    }
}

/// `Err` if `work` was stopped. Any other panic goes on.
pub fn catch<T>(work: impl FnOnce() -> T) -> Result<T, Stopped> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|panic| match panic.downcast::<Stopped>() {
        Ok(stopped) => *stopped,
        Err(other) => resume_unwind(other),
    })
}
