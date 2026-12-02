use coffret_model::Passphrase;
use coffret_usecase::sync::{sync_folders, ScanScope, SyncOutcome, SyncRequest};
use coffret_usecase::Progress;
use tracing::info;

use crate::batch_id::next_batch_id;
use crate::device_time::now;
use crate::error::Result;
use crate::library_ref::LibraryRef;
use crate::open_library::{open_library, OpenLibrary};

impl OpenLibrary {
    /// Carries the folders this device maps into the Library.
    ///
    /// The whole of what this adds to [`sync_folders`] is composition: the two
    /// values a device supplies rather than derives — what it calls this batch
    /// and what its clock says — are drawn here, and the flow runs under the
    /// default policy. Which folders are scanned is not among the arguments, and
    /// cannot be: that is the device's mappings, which the catalog holds
    /// (spec: EP-9).
    ///
    /// `progress` is where the run says which file it is encoding and which
    /// Container it is sending, for a caller with somewhere to show it. A
    /// process that has nowhere passes
    /// [`Unwatched`](coffret_usecase::Unwatched), and the reports end there
    /// rather than the flow asking who is calling. The explorer's server is not
    /// one of those: each step it is told goes onto the work answer a browser
    /// polls.
    ///
    /// The outcome is not a count to glance at. A run that returns `Ok` has not
    /// necessarily backed everything up — a file whose Entry lives in a Pack and
    /// a mapped root the device could not vouch for are both reported rather
    /// than acted on — so [`Findings`](crate::Findings) over what comes back is
    /// the other half of reading it (spec: PK-14, EP-12).
    pub async fn sync(&self, progress: &dyn Progress) -> Result<SyncOutcome> {
        self.sync_within(progress, ScanScope::Mappings).await
    }

    /// The same run, walking only the mapped folders `scope` covers
    /// (spec: EP-10): what a sync a drop armed walks, which is the folders
    /// the drop wrote into. Everything else about the run — the catch-up, the
    /// settling of what an interrupted run left, the relocations — is the
    /// same as [`sync`](Self::sync)'s.
    pub async fn sync_within(
        &self,
        progress: &dyn Progress,
        scope: ScanScope,
    ) -> Result<SyncOutcome> {
        let now = now();
        let batch = next_batch_id(now);

        // The batch id names the spool directory an interrupted run leaves
        // behind (spec: OC-2), so it is worth having in the log of the run that
        // made it. It is opaque and names nothing outside this device.
        info!(
            operation = "sync",
            library = %self.library_id,
            batch = %batch,
            // Whether the walk is narrowed, and nothing about to what: the
            // folders are Entry Paths (spec: EL-1).
            narrowed = !scope.is_mappings(),
            "syncing the mapped folders"
        );
        let outcome = sync_folders(
            SyncRequest::new(
                self.store.as_ref(),
                self.index.as_ref(),
                &self.keys,
                self.local_fs.as_ref(),
                self.local_fs.as_ref(),
                self.trash.as_ref(),
                self.local_fs.as_ref(),
                &self.spool,
                batch,
                now,
            )
            .watched_by(progress)
            .knowing(&self.births)
            .within(scope),
        )
        .await;
        self.fetch_memory.forget_key_table();
        // A write run examines the committed Keyring and repairs it, so what
        // the open found of the set may be repaired by now; the reads after
        // this one read it afresh and say what they find (spec: KL-15).
        let _superseded = self.found_opening.take();
        Ok(outcome?)
    }
}

/// Carries the folders this device maps into the Library `library` names.
///
/// One unlock and one run, which is what a command line does (spec: DK-9). A
/// process that opens a Library once and runs many things over it — the
/// explorer's server — calls [`OpenLibrary::sync`] and reaches the same body.
pub async fn run_sync<P>(
    library: &LibraryRef,
    enter_passphrase: P,
    progress: &dyn Progress,
) -> Result<SyncOutcome>
where
    P: FnOnce() -> Result<Passphrase> + Send,
{
    open_library(library, enter_passphrase)
        .await?
        .sync(progress)
        .await
}

#[cfg(test)]
mod tests {
    use super::run_sync;
    use crate::error::Error;
    use crate::testing::state_dir;

    // Every one of these flows opens the Library first, and opening one reads
    // the settings before it asks for anything: a Library that is not on this
    // device is refused without a Passphrase. The case is here rather than four
    // times over because `run_freeze`, `run_fetch` and `run_fetch_entry` reach
    // the same call — a mistyped `--library` costs nobody a Passphrase, and a
    // script is told which Library is missing rather than told that its empty
    // Passphrase protects nothing.
    #[tokio::test]
    async fn a_library_that_is_not_here_is_refused_before_a_passphrase_is_read() {
        state_dir();
        let unasked = || panic!("no Passphrase may be asked for before a refusal that needs none");

        let result = run_sync(
            &crate::LibraryRef::named("nothing-of-that-name"),
            unasked,
            &coffret_usecase::Unwatched,
        )
        .await;
        assert!(
            matches!(&result, Err(Error::NoSuchLibrary { library, .. }) if *library == crate::LibraryRef::named("nothing-of-that-name")),
            "expected the name to be refused, got {result:?}"
        );
    }
}
