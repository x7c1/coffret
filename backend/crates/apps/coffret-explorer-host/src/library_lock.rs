use coffret_server::{LockCause, ServerState};

/// Whether the Library behind the host is locked (spec: DK-1), as the host
/// asks it before forwarding (spec: LA-14).
///
/// Read from the server's own state rather than kept by the host beside it,
/// so that there is one answer to the question and not two that could
/// disagree. The host's `423` is for the page's sake: what enforces the lock is
/// the server's own custody of the keys, which refuses keyed work whatever the
/// host let through.
pub trait LibraryLock: Send + Sync {
    /// Whether the Library is locked right now.
    fn is_locked(&self) -> bool;

    /// Why it is locked, while it is and where that is known (spec: DK-4).
    ///
    /// No reason by default: a lock the host cannot see the making of is said
    /// with none rather than a guessed one.
    fn locked_by(&self) -> Option<LockCause> {
        None
    }
}

impl LibraryLock for ServerState {
    fn is_locked(&self) -> bool {
        // Asked without a key handle, so a page asking records no presence and
        // defers no lock (spec: DK-4).
        !self.holds_library()
    }

    fn locked_by(&self) -> Option<LockCause> {
        // Without a key handle, for the reason above.
        ServerState::locked_by(self)
    }
}
