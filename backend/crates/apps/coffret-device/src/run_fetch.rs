use coffret_model::{EntryPath, Passphrase};
use coffret_usecase::fetch::{fetch_folders, FetchOutcome, FetchRequest};
use coffret_usecase::Progress;
use tracing::info;

use crate::device_time::now;
use crate::error::Result;
use crate::library_ref::LibraryRef;
use crate::open_library::{open_library, OpenLibrary};

impl OpenLibrary {
    /// Puts the Library into the folders this device maps, under `prefix`.
    ///
    /// The mirror of [`sync`](Self::sync), and the half of the round trip that
    /// makes a second device worth enrolling: it catches this device's catalog
    /// up to the Library's head — from nothing, on a device that has just
    /// joined — and writes the files it is missing into place (spec: CK-9,
    /// EP-10).
    ///
    /// `prefix` narrows the run to one subtree and never widens it; `None` is
    /// everything the mappings cover (spec: EP-9).
    ///
    /// `progress` is where the run says which Container of how many it is on,
    /// for a caller with somewhere to show it. A caller with nowhere — a test,
    /// or a process that watches nothing — passes
    /// [`Unwatched`](coffret_usecase::Unwatched), and the reports end there
    /// rather than the flow asking who is calling.
    ///
    /// There is no batch id and no spool: a fetch commits nothing, and it writes
    /// its scratch into the destination directory, because the rename
    /// that makes a verified file visible has to happen within one filesystem
    /// (spec: EP-11).
    ///
    /// The outcome is not a count to glance at. A folder is a copy of its part
    /// of the Library only where nothing was surfaced and no mapping was
    /// refused: every Entry the run declined — a path the device could not
    /// vouch for, or one carrying the name reserved for the device's own
    /// management area (spec: EP-14) — was left exactly as it was, and every
    /// mapping the device refused is a root it placed nothing under at all, so
    /// [`Findings`](crate::Findings) over what comes back is the other half of
    /// reading it (spec: EP-11, EP-13, KL-7).
    pub async fn fetch(
        &self,
        prefix: Option<EntryPath>,
        progress: &dyn Progress,
    ) -> Result<FetchOutcome> {
        info!(
            operation = "fetch",
            library = %self.library_id,
            "fetching into the mapped folders"
        );
        let mut request = FetchRequest::new(
            self.store.as_ref(),
            self.index.as_ref(),
            &self.keys,
            self.local_fs.as_ref(),
            self.local_fs.as_ref(),
            self.local_fs.as_ref(),
            self.trash.as_ref(),
            self.local_fs.as_ref(),
            self.kept_parcels(),
            now(),
        )
        .watched_by(progress);
        if let Some(prefix) = prefix {
            request = request.under(prefix);
        }

        let mut outcome = fetch_folders(request).await?;
        // A fetch only reads, so a set the open found short is still short to
        // it, and this is where its reader is told (spec: KL-15).
        outcome.short = self.found_opening.said_with(outcome.short);
        Ok(outcome)
    }
}

/// Puts the Library `library` names into the folders this device maps, under
/// `prefix`.
///
/// One unlock and one run, which is what a command line does (spec: DK-9). A
/// process that opens a Library once and runs many things over it calls
/// [`OpenLibrary::fetch`] and reaches the same body.
pub async fn run_fetch<P>(
    library: &LibraryRef,
    enter_passphrase: P,
    prefix: Option<EntryPath>,
    progress: &dyn Progress,
) -> Result<FetchOutcome>
where
    P: FnOnce() -> Result<Passphrase> + Send,
{
    open_library(library, enter_passphrase)
        .await?
        .fetch(prefix, progress)
        .await
}
