use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use coffret_explorer_host::LibraryLock;
use coffret_server::LockCause;

/// Whether the Library is locked, and why, as the case says.
#[derive(Default)]
pub struct LockDouble {
    locked: AtomicBool,
    cause: Mutex<Option<LockCause>>,
}

impl LockDouble {
    /// Locks or unlocks it, with no reason for a lock.
    pub fn set(&self, locked: bool) {
        *self.cause.lock().unwrap() = None;
        self.locked.store(locked, Ordering::SeqCst);
    }

    /// Locks it for `cause`.
    pub fn lock_because(&self, cause: LockCause) {
        *self.cause.lock().unwrap() = Some(cause);
        self.locked.store(true, Ordering::SeqCst);
    }
}

impl LibraryLock for LockDouble {
    fn is_locked(&self) -> bool {
        self.locked.load(Ordering::SeqCst)
    }

    fn locked_by(&self) -> Option<LockCause> {
        *self.cause.lock().unwrap()
    }
}
