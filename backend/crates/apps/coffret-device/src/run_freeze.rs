use std::collections::BTreeSet;

use coffret_format::ChunkSize;
use coffret_model::{EntryPath, Passphrase};
use coffret_usecase::freeze::{
    freeze_folder, preview_freeze, FreezeOutcome, FreezePreview, FreezeRequest,
};
use coffret_usecase::Progress;
use tracing::info;

use crate::batch_id::next_batch_id;
use crate::device_time::now;
use crate::error::Result;
use crate::library_ref::LibraryRef;
use crate::open_library::{open_library, OpenLibrary};

/// How large a Pack comes out by default, in bytes before padding.
///
/// One gibibyte. It lives here rather than in either shell because both of them
/// freeze: the command line takes it as the default of `--target`, and the
/// explorer's server has no flag to take it from at all. Two spellings of one
/// number would be two answers to "how large is a Pack" that nothing keeps in
/// step.
///
/// A default and never a constant of the byte forms: what size serves best is a
/// measurement question about upload and retrieval behaviour, rewrite
/// amplification, object count and provider API overhead (spec: PK-5, PK-6). A
/// Library can be repacked under a different one, so nothing may come to depend
/// on this answer.
pub const DEFAULT_PACK_TARGET: u64 = 1024 * 1024 * 1024;

/// The smallest Pack target a run will take, in bytes before padding.
///
/// One chunk: [`ChunkSize::DEFAULT`] is the plaintext a new Container cuts its
/// body into (spec: FM-6), so a target below it asks for a Pack that cannot
/// fill the first chunk it writes. That is where the floor comes from rather
/// than from anybody's opinion about a sensible size — under it the target has
/// stopped meaning anything the format can act on, and above it the question is
/// the measurement one the target is a parameter for.
///
/// It exists because the flag that carries it is a size in *bytes*, and the
/// number a person thinking in gibibytes types is a single digit. A run under a
/// target of `4` succeeds, cuts one Entry per Pack, and looks exactly like a
/// run that worked (spec: PK-3, PK-4) — so the value is refused where it is
/// read rather than acted on.
pub const MINIMUM_PACK_TARGET: u64 = ChunkSize::DEFAULT.get() as u64;

impl OpenLibrary {
    /// Packs the eligible files under `prefix` into Packs of about `target`
    /// bytes each.
    ///
    /// `prefix` narrows the run to one folder of the Library and never widens
    /// it; `None` is everything the mappings cover (spec: PK-17, EP-9). `only`
    /// narrows it again to exactly those Entry Paths — the files one drop
    /// carried, so a one-file Entry already in the folder is not drawn in — and
    /// `None` is every file under the prefix. Neither makes a file eligible that
    /// is not (spec: PK-1).
    ///
    /// `target` is a parameter and not a constant, and it is one deliberately:
    /// what size serves best is a measurement question about upload and
    /// retrieval behaviour, rewrite amplification, object count and provider API
    /// overhead (spec: PK-5, PK-6). A Library can be repacked under a different
    /// one, so nothing in the byte forms may come to depend on today's answer.
    ///
    /// `progress` is where the run says which Pack it is cutting and which it
    /// is sending, for a caller with somewhere to show it. A process that has
    /// nowhere passes [`Unwatched`](coffret_usecase::Unwatched), and the
    /// reports end there rather than the flow asking who is calling. The
    /// explorer's server is not one of those: each step it is told goes onto
    /// the work answer a browser polls.
    ///
    /// The outcome is not a count to glance at: a file whose Entry an existing
    /// Pack holds is reported rather than repacked, and so is one whose Pack the
    /// Library records no key for, so [`Findings`](crate::Findings) over what
    /// comes back is the other half of reading it (spec: PK-14, PK-11).
    pub async fn freeze(
        &self,
        prefix: Option<EntryPath>,
        only: Option<BTreeSet<EntryPath>>,
        target: u64,
        progress: &dyn Progress,
    ) -> Result<FreezeOutcome> {
        let now = now();
        let batch = next_batch_id(now);

        // The target is the one decision this run makes that another run of the
        // same folder could make differently, so it is what the log keeps about
        // it. The batch id names the spool an interrupted run leaves behind
        // (spec: OC-2). A selection is counted rather than named: its paths are
        // the user's own names for their files (spec: EL-1).
        info!(
            operation = "freeze",
            library = %self.library_id,
            batch = %batch,
            target,
            selection = only.as_ref().map(BTreeSet::len),
            "freezing the mapped folders"
        );
        let mut request = FreezeRequest::new(
            self.store.as_ref(),
            self.index.as_ref(),
            &self.keys,
            self.local_fs.as_ref(),
            self.local_fs.as_ref(),
            &self.spool,
            target,
            batch,
            now,
        )
        .watched_by(progress)
        .knowing(&self.births)
        .sparing(&self.live);
        if let Some(prefix) = prefix {
            request = request.under(prefix);
        }
        if let Some(only) = only {
            request = request.only(only);
        }

        let outcome = freeze_folder(request).await;
        self.fetch_memory.forget_key_table();
        // A write run examines the committed Keyring and repairs it, so what
        // the open found of the set may be repaired by now; the reads after
        // this one read it afresh and say what they find (spec: KL-15).
        let _superseded = self.found_opening.take();
        Ok(outcome?)
    }

    /// Counts what [`freeze`](Self::freeze) would pack under `prefix`, among
    /// `only` where it names files, and what it would leave out.
    ///
    /// The run's own walk and selection, stopped before a file is read: it
    /// reaches no Storage, takes no key, and writes nothing on this device or
    /// in the Library (spec: PK-1, PK-2, EP-10, PK-17). The catalog is read as
    /// it stands rather than caught up first, so a commit another device made
    /// since the last refresh can still move a file between the preview and
    /// the run.
    pub async fn preview_freeze(
        &self,
        prefix: Option<&EntryPath>,
        only: Option<&BTreeSet<EntryPath>>,
    ) -> Result<FreezePreview> {
        Ok(preview_freeze(
            self.index.as_ref(),
            self.local_fs.as_ref(),
            &self.births,
            prefix,
            only,
        )
        .await?)
    }
}

/// Packs the eligible files under `prefix` of the Library `library` names into
/// Packs of about `target` bytes each.
///
/// One unlock and one run, which is what a command line does (spec: DK-9). A
/// process that opens a Library once and runs many things over it calls
/// [`OpenLibrary::freeze`] and reaches the same body.
pub async fn run_freeze<P>(
    library: &LibraryRef,
    enter_passphrase: P,
    prefix: Option<EntryPath>,
    target: u64,
    progress: &dyn Progress,
) -> Result<FreezeOutcome>
where
    P: FnOnce() -> Result<Passphrase> + Send,
{
    open_library(library, enter_passphrase)
        .await?
        .freeze(prefix, None, target, progress)
        .await
}
