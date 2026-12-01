use axum::http::StatusCode;
use coffret_device::{
    CommitError, DeleteError, Error, FetchError, FormatError, FreezeError, IndexError,
    LocalOperation, RenameError, StorageError, SyncError, UnusableReplica,
};

use super::{ApiError, NO_FOLDER_HERE_SAID, STORAGE, UNAUTHENTICATED};

/// What an object that did not arrive at Storage whole is told as, whichever of
/// the two flows that upload one met it: what is at the far end is not what
/// this device sent.
const NOT_WHAT_THIS_DEVICE_SENT: &str = "what reached Storage is not the content this device sent";

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            // A catalog that could not be used, whichever entry point met it:
            // the device layer reports it under this one name, taking it out of
            // the fetch's vocabulary on the way, so it is classified once rather
            // than once per gesture.
            Error::Index { .. } => catalog_unusable().caused_by(error),
            Error::Fetch { cause } => from_fetch(*cause),
            // The same answers, because the verdicts are the same ones: this is
            // EP-9's translation reported on its own, and what a browser does
            // about an unmapped path does not depend on whether a transfer was
            // going to follow it.
            Error::LocalPathNotResolved { cause } => from_fetch(*cause),
            // And the same again for a file turned away on its way into a
            // mapped folder: what a browser can do about an unmapped path, a
            // path no file here can stand for, or a name coffret keeps for
            // itself is the same whichever side of the Library the request was
            // moving the file towards.
            Error::FileNotAdded { cause } => from_fetch(*cause),
            // And once more for a read of what somebody has put in a mapped
            // folder. A name a case-folding volume will not tell apart from
            // this device's own management area is the same verdict about the
            // same disk whether the request was reading that folder or writing
            // into it, and the browser is given the same answer to act on.
            Error::LocalFilesNotRead { cause } => from_fetch(*cause),
            // And a fourth time for the opening of the file this device placed
            // for an Entry, which is the reading a browser does every time
            // somebody opens a picture. The same verdicts about the same path,
            // so the same answers: whether a transfer was going to follow the
            // translation is this server's own business and nothing a page
            // branches on.
            Error::LocalFileNotOpened { cause } => from_fetch(*cause),
            Error::Sync { cause } => from_sync(*cause),
            Error::Freeze { cause } => from_freeze(*cause),
            Error::Delete { cause } => from_delete(*cause),
            Error::Rename { cause } => from_rename(*cause),
            Error::CatchUp { cause } => from_commit(&cause).caused_by(*cause),
            // The look at which heads there are walks the catch-up's own
            // listing, so what refuses it is answered as the catch-up's
            // refusal is: Storage away is `storage`, a catalog that did not
            // answer is the catalog's, and the rest is the control state's
            // (spec: FM-12).
            Error::RemoteHeadNotRead { cause } => from_commit(&cause).caused_by(*cause),
            // The verdict a single writer gets when the folder it was to place
            // into is not the folder the mapping was recorded against — a
            // dropped file, most of the time (spec: EP-13). It is the same state
            // a fetch meets, so it is answered the same way rather than falling
            // into the catch-all below and reaching the browser as a `500` that
            // says nothing about a mapping.
            Error::RootRefused(ref refusal) => {
                let prefix = refusal.prefix.clone();
                ApiError::refused_root(prefix.as_ref(), error)
            }
            // A mapped folder on a filesystem that gives no file lock: a drop
            // is refused there rather than written without one (spec: OC-8).
            // That is where the folder is, which a person can change, and not
            // the server failing, so it is a refusal the explorer shows.
            Error::Local(ref refused) if matches!(refused.operation, LocalOperation::Locking) => {
                ApiError::no_file_lock(error)
            }
            // Everything else a Library can fail at here is the server's own
            // state rather than an answer about the request: a settings file
            // that changed under the process, a mapped
            // root whose own marker this process may not read
            // (`RootUnvouched`, spec: EP-13) — that one deliberately, because
            // the browser is told nothing about a mapping nothing was learned
            // about. There is nothing for the browser to do about any of them.
            // How far one of them reaches inside a request is decided by
            // whoever is taking that request and never by the kind chosen here.
            other => ApiError::server(other),
        }
    }
}

/// What a commit's own failure comes back as, whichever flow met it.
///
/// One classification for the four flows that go through the commit flow — a
/// catch-up replaying the Journal, and a sync, a freeze and a fetch each
/// wrapping what it met there — because a commit's verdict is the same verdict
/// whoever asked for the commit. A wrapping flow that restated a narrower one
/// would file every commit failure as Storage not answering, which is false of
/// most of them — an epoch above all, which no retry mends.
///
/// `commit` is what is classified, and the refusal comes back without a cause:
/// the caller keeps the whole failure as the flow reported it, so that a sync's
/// commit failure reads as a sync's in the log while being answered the way the
/// catch-up's is.
///
/// The distinction a browser can act on first: Storage did not answer, so the
/// catalog stands wherever the flow had got to — for a catch-up a head the
/// Library really committed, since records are applied one at a time — and the
/// control is worth pressing again once there is a bucket to reach. A head the
/// listing named and that could not be opened is on that side of the line too —
/// nothing here can tell an object that has just been pruned from one a proxy
/// swallowed, and both are answered by asking again. So is a first head the
/// commit wrote and the listing after it does not show yet: asking again finds
/// it once the listing does (spec: CP-2).
///
/// A control object that arrived and is not one is `unverified`, for the reason
/// a fetch's mismatches are: what is at the far end is not what this Library
/// names. So are two control objects listed under one name, which is a Library
/// whose exclusion did not hold and which no reader picks a side of
/// (spec: CP-3, FM-12).
///
/// A Journal record or a Snapshot of a schema older than this build reads is
/// `library_predates_format` rather than `unverified`: the Library is not
/// corrupt, it was written before this format, and nothing but making it
/// again reads it ([`ApiError::library_predates_format`]).
///
/// An epoch this device holds no Master Key for is `epoch`, and is neither of
/// those nor any of the rest: it is a state of the Library, permanent until
/// this device is re-enrolled in the new epoch (spec: CP-5, MR-2), so pressing
/// the control again will never clear it. [`ApiError::epoch`] says why it has
/// the status it has.
///
/// Five of the commit's own verdicts are `conflict`: the Library moved
/// underneath the batch while it was being assembled. A path another device's
/// commit claimed meanwhile, a path another device's commit made a file or a
/// folder meanwhile so that the batch would make it both (spec: EP-4, EP-7), a
/// removal another commit already made (spec: CP-18), a change of the batch's
/// that cannot be carried over another commit's renames (spec: EP-7), and the
/// slot lost to other devices on every attempt the commit makes, every rebase
/// clean (spec: CP-4) — each says another device changed the Library, and the
/// batch was not committed (spec: CP-1). A path both a file and a folder is
/// among them because the run that assembled the batch already left out every
/// file it could see would make one, so what reaches the commit is what
/// another device did. Running the same thing again catches up first and
/// plans from the Library as it now stands, so unlike the rest a person can do
/// something about them, and the refusal says what ([`ApiError::conflict`]).
///
/// The rest are `500`. A catalog that would not take a record is this device's
/// own. The commit's other verdicts — a Keyring left incomplete, a committed
/// Keyring it could not repair (spec: KL-16), a Container no catalog maps, a
/// control value it assembled that the rules do not admit, a rename of its own
/// the head does not admit and no other commit explains (spec: FM-15) — are
/// about what this device assembled, and nothing a browser can do differently
/// about; a catch-up, which writes nothing, never reaches them at all. All of
/// them travel to the log, where whoever is keeping the Library will read them,
/// and none of them says anything further to a screen.
fn from_commit(commit: &CommitError) -> ApiError {
    match commit {
        CommitError::Storage(storage) => from_storage(storage),
        // A Keyring no replica of which Storage would hand over, because it no
        // longer takes this device's grant, is that refusal and not Storage
        // failing to answer: the reader meets it first, since a fetch reads the
        // Keyring before any Container, and a retry would meet it again.
        CommitError::KeyringUnreadable {
            cause: UnusableReplica::Unfetchable(fetch),
            ..
        } if matches!(
            fetch.as_ref(),
            CommitError::Storage(StorageError::Unauthenticated { .. })
        ) =>
        {
            grant_not_accepted()
        }
        CommitError::MissingHead { .. }
        | CommitError::FirstHeadUnlisted
        | CommitError::KeyringUnreadable { .. } => storage_did_not_answer(),
        // No control object states a length this build cannot address, so the
        // commit never raises it; named anyway, so that the arm below keeps
        // accusing only the bytes whatever reaches it.
        CommitError::Format(FormatError::UnaddressableOnThisBuild { .. }) => {
            ApiError::could_not_answer()
        }
        // A record this build is too old to apply: what Storage holds is the
        // Library as a newer build wrote it, so nothing at the far end is to
        // blame, and the remedy is this server's own build (spec: FM-9,
        // FM-15).
        CommitError::Format(FormatError::JournalRecordNeedsNewerBuild { .. }) => {
            ApiError::could_not_answer()
        }
        // The other side of the same line: a record, or the checkpoint a
        // catch-up or a restore would start from, of a schema older than this
        // build reads. What Storage holds is a Library written before this
        // format, not one that is corrupt, and the remedy is to make it again
        // (spec: FM-15, FM-16).
        CommitError::Format(
            FormatError::UnsupportedJournalRecordSchema { .. }
            | FormatError::UnsupportedIndexSnapshotSchema { .. },
        ) => ApiError::library_predates_format(),
        CommitError::Format(_) | CommitError::CorruptControlObject { .. } => ApiError::unverified(
            "what Storage answered with is not the control state the Library names",
        ),
        // Storage answered, and what it holds is two control objects where
        // the Library names one (spec: CP-3, FM-12): not control state the
        // Library can be read from, like a corrupt one, and nothing pressing
        // the control again changes.
        CommitError::DuplicateControlObject { .. } => ApiError::unverified(
            "Storage holds two control objects under one name, so the Library is inconsistent",
        ),
        // The records name live Keyring segments that map a current Container
        // twice or not at all (spec: KL-7, KL-20): control state the Library
        // cannot be read from, like a corrupt object.
        CommitError::InconsistentKeyring { .. } => ApiError::unverified(
            "the Library's Keyring does not map every current Container exactly once",
        ),
        CommitError::EpochActivated { .. } => ApiError::epoch(),
        CommitError::Index(_) => catalog_unusable(),
        CommitError::EntryPathCollision { .. }
        | CommitError::FileAndFolder { .. }
        | CommitError::RemovalNotCurrent { .. }
        | CommitError::RebaseConflict { .. }
        | CommitError::ConflictLimitReached { .. } => ApiError::conflict(),
        CommitError::RenameRefused { .. }
        | CommitError::UnmappedContainer { .. }
        | CommitError::UnwritableControlValue { .. }
        | CommitError::IncompleteKeyring { .. }
        | CommitError::UnrepairedKeyring { .. } => ApiError::could_not_answer(),
    }
}

/// What Storage's own verdict comes back as, whichever flow carried it.
///
/// Nearly all of them are Storage not coming through, and a browser is told
/// that and offered the retry. Two are not. A listing that outran the pages
/// this device reads of one: Storage answered every page, so saying it did not
/// answer would be false, and it is answered with a sentence of its own
/// ([`listing_ran_past_its_cap`]). And a credential Storage no longer takes —
/// a grant that ran out or was revoked — which no retry mends and one gesture
/// does, so it carries a reason a page can offer that gesture from
/// ([`grant_not_accepted`]). Every variant is listed rather than left to a
/// wildcard, so that a verdict added to the port has to be placed here on
/// purpose. The refusal comes back without a cause, for the reason
/// [`from_commit`]'s does.
fn from_storage(storage: &StorageError) -> ApiError {
    match storage {
        StorageError::ListingPastCap { .. } => listing_ran_past_its_cap(),
        StorageError::Unauthenticated { .. } => grant_not_accepted(),
        StorageError::NotFound { .. }
        | StorageError::AlreadyExists { .. }
        | StorageError::PermissionDenied { .. }
        | StorageError::LimitReached { .. }
        | StorageError::IntegrityMismatch { .. }
        | StorageError::NotPurged { .. }
        | StorageError::Unsupported { .. }
        | StorageError::Rejected { .. }
        | StorageError::MalformedResponse { .. }
        | StorageError::LengthMismatch { .. }
        | StorageError::LengthOverrun { .. }
        | StorageError::ObjectTooLong { .. }
        | StorageError::Io { .. }
        | StorageError::RateLimited { .. }
        | StorageError::ServiceUnavailable { .. }
        | StorageError::Timeout { .. }
        | StorageError::Transport { .. }
        | StorageError::Model(_) => storage_did_not_answer(),
    }
}

/// A catalog that could not be used, whichever flow or door met it.
///
/// This device's own state rather than an answer about the request, and nothing
/// a browser can do differently about, so it is a `500` whose cause goes to the
/// log. One function because it is one verdict: a device refusal reports it as
/// [`Error::Index`] from every entry point, and a sync, a freeze, a fetch or a
/// catch-up that met it inside its own flow carries it in that flow's
/// vocabulary — each of which is sent here rather than deciding for itself.
fn catalog_unusable() -> ApiError {
    ApiError::could_not_answer()
}

/// Storage did not come through: the failure the retry is offered from.
///
/// One sentence for every flow, written once, because it is the one a browser
/// shows beside a button that asks again.
fn storage_did_not_answer() -> ApiError {
    ApiError::plain(
        StatusCode::BAD_GATEWAY,
        STORAGE,
        "the Library's Storage did not answer".to_owned(),
    )
}

/// Storage no longer takes this device's credential: the grant ran out, or the
/// person revoked it.
///
/// Still `storage`, and still `502`: what is wrong is on that side, and a
/// screen that branches on the kind alone shows it where it shows every other
/// Storage refusal. But with a reason, `unauthenticated`, because this is the
/// one Storage refusal pressing the same control again will never clear, and
/// the one a page can do something else about: on Google Drive a grant from a
/// consent screen in testing runs out after seven days, and renewing it is a
/// consent page away (`POST /api/reconnect`). The sentence names neither the
/// provider nor the gesture, because this side does not know which provider
/// the flow was on; the page that offers the gesture does.
fn grant_not_accepted() -> ApiError {
    ApiError::plain(
        StatusCode::BAD_GATEWAY,
        STORAGE,
        "the Library's Storage no longer accepts this device's grant".to_owned(),
    )
    .because(UNAUTHENTICATED)
}

/// A listing of Storage that did not end within the pages this device reads.
///
/// Still `storage`, because what is wrong is on that side and nothing a browser
/// branches on differs. But not the sentence above, which would be false:
/// Storage answered every page it was asked for, and what happened is that the
/// listing went on past the cap this device puts on one. One sentence for the
/// Storage port's cap, whichever flow met it, for the reason the one above is
/// one.
fn listing_ran_past_its_cap() -> ApiError {
    ApiError::plain(
        StatusCode::BAD_GATEWAY,
        STORAGE,
        "the Library's Storage answered, but its listing ran past the cap on how many pages \
         this device reads of one"
            .to_owned(),
    )
}

/// What a sync's own failure comes back as.
///
/// One distinction is worth drawing, and it is the one the fetch draws: Storage
/// did not answer. That is the failure somebody can act on — the connection is
/// gone, the grant has run out — and it is the one the retry is offered from, so
/// it says so rather than arriving as "the server could not answer" beside a
/// button. A commit's failure is classified as every commit's is
/// ([`from_commit`]).
///
/// Everything else is this device: its catalog, its disk, a filename that spells
/// no Entry Path, two files claiming one (spec: EP-1, EP-4), a folder whose name
/// folds to `.coffret` without being it (spec: EP-14). None of them is anything
/// a browser can do differently about. The last two are remedied by renaming
/// something, and that is not a page's gesture either: what would be renamed is
/// a local path, which does not cross this boundary at all (spec: EL-1), so the
/// sentence naming the folder is the one a terminal shows and the page is told
/// the run stopped. An object that did not arrive at Storage whole is
/// `unverified` for the reason the fetch's mismatches are: what is at the far
/// end is not the content this device named.
///
/// And one is drawn out of the Index's own failures: pending rows another run
/// on this device owns (spec: OC-2). The Index answered, and said those rows
/// were busy — it is not a catalog that could not be used, and it is answered
/// with a refusal that says what to wait for ([`ApiError::pending_rows_busy`]).
fn from_sync(cause: SyncError) -> ApiError {
    let refusal = match &cause {
        SyncError::Storage(storage) => from_storage(storage),
        SyncError::Commit(commit) => from_commit(&commit.error),
        SyncError::TransferCorrupted { .. } => ApiError::unverified(NOT_WHAT_THIS_DEVICE_SENT),
        SyncError::Index(IndexError::PendingRowsBusy { .. }) => ApiError::pending_rows_busy(),
        SyncError::Index(_) => catalog_unusable(),
        SyncError::Format(_)
        | SyncError::Io { .. }
        | SyncError::UnrepresentableName { .. }
        | SyncError::FoldedReservedName { .. }
        | SyncError::PathCollision { .. } => ApiError::could_not_answer(),
    };
    refusal.caused_by(cause)
}

/// What a freeze's own failure comes back as.
///
/// The same line the sync draws, and for the same reason: Storage did not
/// answer is the failure somebody can act on, and it is the one the retry is
/// offered from — so it says so rather than arriving as "the server could not
/// answer" beside a button that packs the book again. The commit's failures are
/// answered as the sync answers them.
///
/// A Pack whose object did not arrive whole is `unverified` for the reason the
/// sync's is: what is at the far end is not the content this device sent, and
/// the batch was never committed.
///
/// Everything else is this device: its catalog, its disk, a filename that spells
/// no Entry Path, two files claiming one (spec: EP-1, EP-4), a folder whose name
/// folds to `.coffret` without being it (spec: EP-14), and a file that stopped
/// being the file the scan measured while its Pack was being written. None of
/// them is anything a browser can do differently about, and the rename that
/// remedies two of them is made at a terminal for the reason the sync's is — and
/// none of them costs the retry, which is offered from
/// the stopped state whatever stopped it: a freeze that failed committed nothing
/// (spec: CP-1), so every page is still sitting in the folder and eligible
/// again.
///
/// Pending rows another run on this device owns are answered as the sync
/// answers them ([`ApiError::pending_rows_busy`]), for its reason (spec: OC-2).
fn from_freeze(cause: FreezeError) -> ApiError {
    let refusal = match &cause {
        FreezeError::Storage(storage) => from_storage(storage),
        FreezeError::Commit(commit) => from_commit(&commit.error),
        FreezeError::TransferCorrupted { .. } => ApiError::unverified(NOT_WHAT_THIS_DEVICE_SENT),
        FreezeError::Index(IndexError::PendingRowsBusy { .. }) => ApiError::pending_rows_busy(),
        FreezeError::Index(_) => catalog_unusable(),
        FreezeError::Format(_)
        | FreezeError::Io { .. }
        | FreezeError::UnrepresentableName { .. }
        | FreezeError::FoldedReservedName { .. }
        | FreezeError::PathCollision { .. }
        | FreezeError::SourceChanged { .. } => ApiError::could_not_answer(),
    };
    refusal.caused_by(cause)
}

/// What a deletion's own failure comes back as.
///
/// The line the sync and the freeze draw, for their reason: Storage not
/// answering is the failure a retry is offered from, and a commit's failure is
/// classified as every commit's is ([`from_commit`]) — which is where a
/// deletion planned over a Library another device changed meanwhile becomes a
/// `conflict` rather than a server that could not answer. A rebuilt Pack whose
/// object did not arrive whole is `unverified` for the reason a freeze's is.
///
/// Everything else is this device or this catalog: its spool, its catalog, a
/// Container to rebuild that the committed Keyring says nothing about
/// (spec: KL-7), a Pack that could not be encoded. A deletion that failed
/// committed nothing (spec: CP-1), so every Entry it named is still in the
/// Library and the same request can be made again.
///
/// Pending rows another run on this device owns are answered as the sync
/// answers them ([`ApiError::pending_rows_busy`]), for its reason (spec: OC-2).
fn from_delete(cause: DeleteError) -> ApiError {
    let refusal = match &cause {
        DeleteError::Storage(storage) => from_storage(storage),
        DeleteError::Commit(commit) => from_commit(&commit.error),
        DeleteError::TransferCorrupted { .. } => ApiError::unverified(NOT_WHAT_THIS_DEVICE_SENT),
        DeleteError::Index(IndexError::PendingRowsBusy { .. }) => ApiError::pending_rows_busy(),
        DeleteError::Index(_) => catalog_unusable(),
        DeleteError::Format(_) | DeleteError::Io { .. } | DeleteError::UnmappedContainer { .. } => {
            ApiError::could_not_answer()
        }
    };
    refusal.caused_by(cause)
}

/// What a rename's own failure comes back as: the move route's.
///
/// The verdicts a rename shares with every other flow are placed as theirs are
/// — Storage, the commit, the catalog — and its own refusal of the set is a
/// `refused_move`, in the words a preview shows it in.
fn from_rename(cause: RenameError) -> ApiError {
    let refusal = match &cause {
        RenameError::Storage(storage) => from_storage(storage),
        RenameError::Commit(commit) => from_commit(&commit.error),
        RenameError::Index(IndexError::PendingRowsBusy { .. }) => ApiError::pending_rows_busy(),
        RenameError::Index(_) | RenameError::NotRelocated { .. } => catalog_unusable(),
        RenameError::Refused(refused) => ApiError::move_refused_by(refused),
    };
    refusal.caused_by(cause)
}

/// What a fetch's own failure comes back as.
///
/// The distinctions are the ones a browser can act on. A path the Library holds
/// nothing at is the request's; a path no mapping reaches is this device's, and
/// the explorer says so as "No folder chosen for … yet" (spec: EP-9). A
/// Storage that did not answer and a Container that did not authenticate are
/// both `502`, and deliberately: the bytes never reached disk either way
/// (spec: EP-11), the failure is upstream of the browser, and there is nothing
/// the browser could do differently about the two. A failure the fetch met in
/// the commit flow is classified as every commit's is ([`from_commit`]).
fn from_fetch(cause: FetchError) -> ApiError {
    match cause {
        FetchError::EntryNotCurrent { .. } => ApiError::no_such_entry(),
        FetchError::UnmappedEntryPath { .. } => {
            ApiError::declined_as("unmapped", NO_FOLDER_HERE_SAID, cause)
        }
        FetchError::UnmaterializablePath { .. } | FetchError::LocalPathCollision { .. } => {
            ApiError::declined_as(
                "unmaterializable",
                "this device cannot hold a file at that path",
                cause,
            )
        }
        // Its own reason rather than `unmaterializable`, because the two send a
        // person to different places: that one says no local name can stand for
        // the path at all, and this says exactly one name in it is coffret's own
        // (spec: EP-11's scratch, EP-14's management area). The component stays
        // out of the body the way an Entry Path does — it is a piece of one —
        // and the sentence names the reserved names instead, which nobody chose.
        // Both of them rather than the one this path carries, since the component
        // is what stayed out: a person reads this beside the name they dropped,
        // and a sentence naming no name at all would leave them working out for
        // themselves which of their components it meant.
        //
        // Both of them and no spelling of either, which is what the arm below is
        // for: `.COFFRET` is nothing coffret keeps for itself, and a sentence
        // saying it did would have somebody reading their own folder off the
        // screen beside a claim about it that is not true.
        FetchError::ReservedComponent { .. } => ApiError::declined_as(
            "reserved",
            "that path carries a name coffret keeps for itself inside a mapped folder: \
             `.coffret`, or a name beginning `.coffret-fetch-`",
            cause,
        ),
        // The same reason, because it is the same thing for a browser to show
        // and the same thing to do about: one name is not available, and the
        // rest of the path is fine. What differs is the sentence, and all of it
        // differs. The name is the person's rather than coffret's; the folder
        // may be standing *in* the one they asked for rather than in the path,
        // since a listing is refused whole where a name in it folds (spec:
        // EP-14), so "that path carries" would be false of it; and the gesture
        // is a rename where the one above is a different path.
        //
        // The spelling still cannot be said here, the component being a piece of
        // an Entry Path (spec: EL-1). What the sentence offers instead is the
        // one name it may say and the relation the person's own name has to it,
        // which is enough to find on a screen.
        FetchError::FoldedReservedComponent { .. } => ApiError::declined_as(
            "reserved",
            "a name in that path, or in a folder standing in it, differs from `.coffret` only \
             in case — and `.coffret` is the name coffret keeps for its own folder inside a \
             mapped folder, which it recognizes by name. Rename that folder, or ask for a path \
             that does not carry the spelling",
            cause,
        ),
        // A reason of its own rather than `reserved`, because that one's
        // sentence is about names coffret keeps and this folder is the
        // desktop's: its trash, which coffret keeps out of the Library
        // (spec: EP-16). The folder's name stays out of the body the way any
        // component of an Entry Path does, and the sentence names the shape of
        // the names a desktop writes instead.
        FetchError::TrashFolderComponent { .. } => ApiError::declined_as(
            "trash_folder",
            "that path lands in the folder the desktop keeps its trash in directly under a \
             mapped root (`.Trash`, `.Trashes` or `.Trash-` and a number), which coffret \
             keeps out of the Library: nothing in it is backed up",
            cause,
        ),
        // A reason of its own again, for the same reason: the name is the
        // operating system's, neither coffret's nor the desktop's trash, and a
        // scan leaves it out (spec: EP-17). A page filters such names out of a
        // browser's drop before sending, so this is met only by a path that
        // arrives anyway. The name stays out of the body as any component does.
        FetchError::SystemFileComponent { .. } => ApiError::declined_as(
            "system_file",
            "that path carries a name the operating system keeps beside a person's files \
             (`.DS_Store`, `Thumbs.db`, a name beginning `._`, and the like), which coffret \
             keeps out of the Library: nothing at it is backed up",
            cause,
        ),
        FetchError::Storage(ref storage) => from_storage(storage).caused_by(cause),
        FetchError::ContainerUnreachable { .. } => storage_did_not_answer().caused_by(cause),
        FetchError::Commit(ref commit) => from_commit(commit).caused_by(cause),
        // This build cannot address a length the Container states, which says
        // nothing about what Storage answered with: a 64-bit build opens what
        // this one refuses. So it is not `unverified`, and it is nothing a
        // browser can do differently about either — it is this server's own
        // limit, and it goes to the log as that.
        FetchError::Format(FormatError::UnaddressableOnThisBuild { .. }) => ApiError::server(cause),
        FetchError::Format(_)
        | FetchError::CiphertextMismatch { .. }
        | FetchError::ContentMismatch { .. }
        | FetchError::EntryMissing { .. }
        | FetchError::UnmappedContainer { .. } => {
            ApiError::unverified("what Storage answered with is not the content the Library names")
                .caused_by(cause)
        }
        // A mapped root that is not the folder its mapping was recorded against
        // is this device's configuration rather than the server failing
        // (spec: EP-13), so it is refused with a reason of its own: the gesture
        // that remedies it is at a terminal, and a person told only that the
        // server could not answer would never learn there is one.
        FetchError::RefusedRoot(ref refusal) => {
            let prefix = refusal.prefix.clone();
            ApiError::refused_root(prefix.as_ref(), cause)
        }
        // Named because the vocabulary still has the variant, and never met
        // from a device refusal: the device layer lifts it out into its own
        // `Index` before wrapping the rest. Sent to the same classification as
        // that one all the same, so the two cannot come to answer differently.
        FetchError::Index(_) => catalog_unusable().caused_by(cause),
        // A fetch into a mapped folder whose filesystem gives no file lock is
        // refused the way a drop into one is.
        FetchError::Io {
            operation: LocalOperation::Locking,
            ..
        } => ApiError::no_file_lock(cause),
        // A time this device's clock cannot reach is this device's limit, as
        // the disk's own refusal is, and nothing a browser can do differently
        // about either.
        FetchError::Io { .. } | FetchError::UnstampableMtime { .. } => ApiError::server(cause),
    }
}
