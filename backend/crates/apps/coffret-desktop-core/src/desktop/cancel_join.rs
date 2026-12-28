use std::time::Duration;

use super::Desktop;

/// How long ending a join is waited for. What it is in the middle of is let go
/// of at its next wait, and the longest stretch without one is deriving a key
/// from the Passphrase, about a second.
const DEADLINE: Duration = Duration::from_secs(5);

impl Desktop {
    /// Gives up the join under way, where there is one: what the shell does as
    /// the window it was asked for in closes (spec: LA-50).
    ///
    /// By the time this returns nothing of it is on the device, so that a shell
    /// that ends its process next leaves nothing half built behind. It waits on
    /// the core's runtime, so it is for the shell's threads and not for a task.
    pub fn cancel_join(&self) {
        let cancelled = self
            .runtime
            .block_on(async { tokio::time::timeout(DEADLINE, self.shared.joins.cancel()).await });
        if cancelled.is_err() {
            tracing::warn!("a join was given up and did not end in time");
        }
    }
}
