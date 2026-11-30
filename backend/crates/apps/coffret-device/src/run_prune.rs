use coffret_model::Passphrase;
use coffret_usecase::prune::{prune_journal, PruneOutcome, PruneRequest};
use tracing::info;

use crate::error::Result;
use crate::library_ref::LibraryRef;
use crate::open_library::{open_library, OpenLibrary};

impl OpenLibrary {
    /// Removes the Journal records the Snapshot of the Library's head covers,
    /// all but the head itself, then the Keyring generations the live segments
    /// that Snapshot records superseded, and then the ordinary Snapshots older
    /// than it and the pieces at or below its head it does not list
    /// (spec: CK-4, CK-5, CK-6, KL-18).
    ///
    /// The Snapshot is made sure of first — the one another device wrote, or
    /// this device's catalog written into the head's slot (spec: CK-8) — and
    /// nothing is removed unless it records the live Keyring segments the head
    /// stands on and each of their sets is complete on Storage; a refusal says
    /// which (spec: CK-5). Everything removed goes to the provider's trash,
    /// recoverable. Nothing else on Storage is touched: not the Snapshot rested
    /// on or a piece it lists, no live Keyring segment of the head, no
    /// Container (spec: CK-6). Anything the provider would not trash is
    /// reported in the outcome, and the next prune takes it.
    ///
    /// Nothing calls this but a person asking for it: no flow prunes after a
    /// commit or a checkpoint.
    pub async fn prune(&self) -> Result<PruneOutcome> {
        info!(
            operation = "prune",
            library = %self.library_id,
            "pruning the Journal records the head's checkpoint covers"
        );
        Ok(prune_journal(PruneRequest::new(
            self.store.as_ref(),
            self.index.as_ref(),
            &self.keys,
        ))
        .await?)
    }
}

/// Prunes the Journal of the Library `library` names.
///
/// One unlock and one run, which is what a command line does (spec: DK-9). A
/// process that opens a Library once and runs many things over it calls
/// [`OpenLibrary::prune`] and reaches the same body.
pub async fn run_prune<P>(library: &LibraryRef, enter_passphrase: P) -> Result<PruneOutcome>
where
    P: FnOnce() -> Result<Passphrase> + Send,
{
    open_library(library, enter_passphrase).await?.prune().await
}
