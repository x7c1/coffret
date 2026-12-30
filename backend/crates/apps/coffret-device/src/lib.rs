//! What one device keeps for a Library, and how it opens one.
//!
//! Every flow coffret performs already exists as a library call — the sync, the
//! freeze, the fetch, the catalog, the two gateways, the byte forms and the
//! keys — and until this crate nothing composed them. That is what this is: the
//! composition root, the place where "a Library on this device" stops being an
//! argument list and becomes a directory with a Master Key, a catalog, a spool,
//! and a note of where its Storage is.
//!
//! It is a library and not a command for one reason. The browser-based explorer
//! will do the same things — open a Library, record a mapping, eventually
//! create one — and two implementations of "where a device keeps a Library"
//! would disagree the first time either changed. The command line is a shell
//! over this; so is the explorer.
//!
//! # One directory per Library
//!
//! Under the state directory the platform names — `$XDG_STATE_HOME`, or
//! `$HOME/.local/state` where that is unset:
//!
//! ```text
//! coffret/libraries/<library id>/
//!   settings.json      where the Library lives, and a copy of its name
//!   master-key.cfmk    the Master Key under the Passphrase (spec: KD-9)
//!   account.cfke       the key to its account's grant (spec: KD-12), Drive only
//!   index.sqlite       the catalog
//!   server-key         the running server's key ([`ServerKey`]), while one runs
//!   server.lock        that server's hold on the Library ([`ServerLock`])
//!   spool/             encrypted Containers waiting to be uploaded
//!
//! coffret/accounts/<account name>/
//!   token-cache.cftc   the account's sealed OAuth grant (spec: KD-10)
//!   settings.json      the OAuth client that grant was issued to
//!
//! coffret/join.lock    the lock a running join or creation of a Library holds,
//!                      so that one runs at a time
//! ```
//!
//! `<library id>` is the Library's ID (spec: FM-18), so nothing a person chose
//! names a directory. The Library's name is the Library's own, the same on
//! every device: it is chosen at [`create_library`], kept in the catalog on
//! Storage under the Master Key (spec: FM-15, FM-16), and copied into
//! `settings.json` at every creation, join and unlock, which is what lets a
//! device list and find its Libraries by name before one is unlocked
//! ([`LibraryDir::find`], [`LibraryRef`]). A Library a build before names put
//! here is in a directory named after what this device called it then; the
//! first [`open_library`] gives the Library that name and moves the directory
//! to its ID. A server moves it before it unlocks it instead
//! ([`move_to_its_id`]), keeping the directory's name in `settings.json` for
//! the unlock to give. The six files and the directory are created owner-only,
//! and none of them is named in `settings.json` — the layout is the single
//! answer to where each piece is.
//!
//! A grant is the one thing a Library uses that is not kept in its directory. It
//! belongs to the device and the Storage account a person consented as, so a
//! device keeps one per account, under an account-cache key of its own; each
//! Library that references the account holds that key in its envelope, wrapped
//! under its own purpose key and bound to the account's device-local name
//! (spec: SA-8, SA-9). Unlocking any one of those Libraries opens the account's
//! grant, and an account no Library's settings name any longer is discarded the
//! next time the accounts are opened.
//!
//! Four of the six are the Library as this device keeps it. The other two are
//! not: [`ServerKey`] and [`ServerLock`] belong to one running process — the key
//! redrawn every time a server starts and meaningless once it stops, the lock
//! held for exactly as long as that server runs and released by the operating
//! system however it ends (spec: LA-4, LA-8). They sit here because they are
//! about this Library on this device, and because this directory is already the
//! one place only the owner's account can read.
//!
//! [`STATE_DIRECTORY`] stands in for the `coffret` directory itself rather than
//! for what is above it, so a Library of a run under it is at
//! `$COFFRET_STATE_DIR/libraries/<library id>/` and not under a second
//! `coffret`.
//!
//! # What the settings file is for
//!
//! [`DeviceSettings`] is a contract rather than a convenience: the explorer will
//! read the same file, so it is versioned, and a version this build does not
//! know is refused rather than repaired. It holds which Library this is, where
//! on Storage it is, and the copy of its name — and no credential a device
//! could not obtain again for itself.
//!
//! # Two ways a Library appears here, and what a device does with one
//!
//! [`create_library`] draws a Master Key, stores it under the Passphrase, and
//! hands back the [`RecoveryCode`] — the one copy of that key which exists off
//! the device — writing the Library's name into its first head.
//! [`join_library`] is the same directory built from such a code: the Master
//! Key is entered rather than drawn, nothing is written to Storage, because the
//! Library is already there, and the name is read from the catalog the join
//! replays rather than given.
//!
//! [`run_sync`], [`run_freeze`], [`run_fetch`] and [`run_fetch_entry`] are the
//! flows over a Library that exists. Each one opens the Library, supplies the
//! two values a device provides rather than derives — what it calls this batch
//! and what its clock says — and runs the use case. Which folders any of them
//! touches is never an argument: that is the device's mappings, which the
//! catalog holds (spec: EP-9).
//!
//! [`run_catch_up`] is the fifth and the smallest: it brings the catalog to the
//! Library's head and stops there (spec: CK-9), which is the first step of the
//! other four on its own. Nothing is scanned, uploaded, fetched or placed, so a
//! device that has just joined learns what the Library holds without a single
//! Container being read — and every row it learns of is `remote` until somebody
//! asks for one (spec: EP-10), save the files of a batch this device committed
//! and never finished recording, which the catch-up completes (spec: OC-7).
//!
//! [`run_prune`] takes away rather than brings over: it removes the Journal
//! records the Snapshot of the head covers, once that Snapshot stands and the
//! committed Keyring set is complete, and then the Keyring generations the
//! live segments that Snapshot records superseded (spec: CK-4, CK-5, CK-6, KL-18). It runs
//! only when somebody asks for it.
//!
//! [`run_repack`] neither brings anything over nor takes anything away: it
//! rewrites the Packs holding one folder's Entries into Packs cut in Entry Path
//! order, carrying every Entry as it was (spec: PK-8, PK-23). It too runs only
//! when somebody asks for it.
//!
//! # One unlock, or one process
//!
//! Each of those is one unlock and one run, which is what a command does.
//! A process that stays up — the explorer's server — opens the Library once and
//! runs many things over it, so every flow also exists as a method on
//! [`OpenLibrary`]: [`sync`](OpenLibrary::sync), [`freeze`](OpenLibrary::freeze),
//! [`fetch`](OpenLibrary::fetch), [`fetch_entry`](OpenLibrary::fetch_entry),
//! [`catch_up`](OpenLibrary::catch_up), [`rename`](OpenLibrary::rename),
//! [`prune`](OpenLibrary::prune) and [`repack`](OpenLibrary::repack) are the
//! bodies, and each `run_` call is `open_library` followed by one of them.
//! There is one body per flow, so neither shell can drift from the other.
//!
//! An open Library also answers what a person browsing one asks, out of the
//! catalog and without touching Storage: [`folders`](OpenLibrary::folders) and
//! [`list`](OpenLibrary::list) read the Library as folders (spec: EP-2),
//! [`state_of`](OpenLibrary::state_of) says whether this device has one Entry's
//! file (spec: EP-10), [`local_path_of`](OpenLibrary::local_path_of) says where
//! it belongs (spec: EP-9), and
//! [`open_local_file`](OpenLibrary::open_local_file) holds its confined reader
//! open (spec: EP-8). [`EntryFetches`] is what a process
//! serving more than one reader wraps [`fetch_entry`](OpenLibrary::fetch_entry)
//! in, so two readers asking for one Entry at once fetch it once.
//!
//! And it takes a file the other way. [`add_file`](OpenLibrary::add_file)
//! writes a file somebody handed this device into the folder the mappings put it
//! in (spec: EP-9), whole or not at all (spec: EP-11) — which is the same gesture
//! as copying it in by hand, and is carried into the Library by the same
//! [`sync`](OpenLibrary::sync). Until one has run, such a file is on this device
//! and not in the Library, which is what
//! [`added_locally`](OpenLibrary::added_locally) reads a mapped folder for and
//! [`added_at`](OpenLibrary::added_at) answers about one path.
//!
//! # Reading what a run answered
//!
//! A run that returns `Ok` has not necessarily backed up or placed everything,
//! and every outcome says so in its own words. [`Findings`] is the one view over
//! all of them — the files a run left alone, the mapped roots the device could
//! not vouch for, the Containers the committed Keyring records no key for, the
//! batches the run settled — so that the command line and the explorer read the
//! same answer rather than each choosing which half to show
//! (spec: PK-14, EP-11, EP-12, KL-7).
//!
//! # The Passphrase, and what it does not reach
//!
//! [`open_library`] spends the Passphrase once and derives what the flows need.
//! What it hands back holds those keys, and they are wiped when it is dropped;
//! how long that is is the shell's to decide (spec: DK-1, DK-9). A command drops
//! it when the run ends, so one process is one unlock. A process that stays up —
//! the explorer's server — drops it when the idle interval locks the Library or
//! the server stops (spec: DK-4), which is why nothing here holds a second
//! copy for a caller to keep past that.
//!
//! Every call that needs a Passphrase takes it as a callback rather than as a
//! value, and calls it only once every refusal that needs no key has passed. A
//! name nobody can read, a Library that is not on this device, a name two
//! Libraries here carry, a bucket that does not answer: none of those is worth
//! a person typing a Passphrase twice to be told about. A Recovery Code reaches
//! [`join_library`] the same way and for the same reason: it is the Master Key
//! in the form a person writes down (spec: KD-11), so it is asked for after
//! those refusals and never taken as a value a caller could print or leave in a
//! command line.
//!
//! Recording a mapping needs no Passphrase at all, because a mapping is device
//! state in a plaintext catalog and says nothing the Library keeps secret
//! (spec: CK-7).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

// What a Library that reaches Drive opens its account's grant through
// (spec: SA-8, SA-9).
mod account_dir;
mod account_envelope;
mod account_grant;
mod account_name;
mod account_settings;
mod accounts;

// Which set of colours this device's explorer is drawn in, what its tree was
// last filtered by, and the file both are kept in beside the Libraries.
mod appearance;
pub use appearance::Appearance;

mod filter_settings;
pub use filter_settings::{FilterSettings, MOST_FILTER_NAME_CHARS};

mod explorer_file;
pub use explorer_file::ExplorerFile;

mod add;
pub use add::{AddedFile, IncomingFile, KeptAside, LocalAdditions, Replacing};

// A drop of files and folders by their paths on this device, walked through the
// scan's own confined listing and held under a one-time handle for the import
// that carries it in (spec: EP-8, EP-11).
mod drops;
pub use drops::{
    walk_drop, DropReader, DropRefusal, Dropped, DroppedFile, DroppedRow, DroppedSet, Drops,
    NotTakenRow, DROP_LIFETIME, HELD_DROPS,
};

// A drop's choice to add its files as a Pack, kept until a freeze has decided
// them (spec: PK-17).
mod reservations;

mod authorize;
pub use authorize::{authorize, AuthorizeRequest};

// The name a run gives its batch: a value every flow supplies rather than
// derives, and not anything a caller should have to invent (spec: OC-2).
mod batch_id;

mod browse;
pub use browse::{ChildFolder, EntryState, FileRow, FilesBeside, FolderListing, LibraryTotals};

mod change_passphrase;
pub use change_passphrase::change_passphrase;

mod create_library;
pub use create_library::{create_library, CreateLibraryRequest, CreatedLibrary, NewProvider};

mod device_settings;
pub use device_settings::{DeviceSettings, ProviderSettings};

// The moment a run stands at, read once at its start and supplied to the flow
// rather than derived by it (spec: CP-7).
mod device_time;

// The three things every Drive flow here is built from, kept in one place so
// that the cache one command writes is the cache the next one reads.
mod drive;

mod drive_grant;
pub use drive_grant::DriveGrant;

mod entry_fetches;
pub use entry_fetches::EntryFetches;

mod error;
pub use error::{
    ClientMismatch, CreationStep, Error, JoinRefusal, JoinedPlace, MismatchedLibrary, Result,
};

mod finding;
pub use finding::Finding;

mod finding_reason;
pub use finding_reason::FindingReason;

mod findings;
pub use findings::Findings;

// Reading one folder of the Library out of Entry Paths: what is inside it, and
// what a child of it is called. Two rules of EP-2's separator, in one place,
// because the listing and the files added beside it have to draw the same
// boundary or a row falls between them.
mod folder_paths;

mod join_library;
pub use join_library::{
    join_library, FoundOnStorage, JoinLibraryRequest, JoinProgress, JoinedLibrary, JoinedProvider,
};

mod kept_parcels;

mod library_dir;
pub use library_dir::{state_directory, LibraryDir, STATE_DIRECTORY};

mod library_on_device;
pub use library_on_device::LibraryOnDevice;

mod library_ref;
pub use library_ref::LibraryRef;

// The three things both ways of putting a Library on this device write once its
// Master Key and its place on Storage are decided.
mod library_files;

mod let_go_parcels;

// Where one Entry's file belongs on this device, which is EP-9 asked of the use
// case rather than answered again here.
mod local_path;

mod local_file;
pub use local_file::LocalFile;

mod open_local_file;

mod mapping;
pub use mapping::{mappings, set_mapping};

mod mapping_listing;
pub use mapping_listing::MappingListing;

mod marker_record;
pub use marker_record::MarkerRecord;

mod marker_request;
pub use marker_request::MarkerRequest;

mod recorded_mapping;
pub use recorded_mapping::RecordedMapping;

mod open_library;
pub use open_library::{move_to_its_id, open_library, FoundOpening, OpenLibrary};

// How a device's own files are created: owner-only, and through a rename, so an
// interrupted write leaves what was there rather than half of what replaces it.
mod owner_only;

// What putting a Library on this device reaches past this crate for — the
// catalog file and the transport to Drive — in one value, so that a case can
// stand in for either and what ships builds both the one way.
mod reach;

mod recovery_code;
pub use recovery_code::recovery_code;

mod referencing_passphrase;
pub use referencing_passphrase::ReferencingPassphrase;

mod run_catch_up;
pub use run_catch_up::run_catch_up;

// Deleting Entries from the Library, and counting a deletion before it is
// asked for: methods on an open Library, for the explorer's server.
mod run_delete;

mod run_fetch;
pub use run_fetch::run_fetch;

mod run_fetch_entry;
pub use run_fetch_entry::run_fetch_entry;

// Reading a listed folder's Container fronts ahead of the fetch that wants them.
mod read_fronts;
pub use read_fronts::FRONTS_PER_LISTING;

mod run_freeze;
pub use run_freeze::{run_freeze, DEFAULT_PACK_TARGET, MINIMUM_PACK_TARGET};

mod run_prune;
pub use run_prune::run_prune;

// What the writers of a process that is gone left in the mapped folders, which
// a server removes as it opens the Library (spec: OC-8).
mod left_behind;

mod run_repack;
pub use run_repack::run_repack;

mod run_rename;
pub use run_rename::run_rename;

// What a move of files and folders would do, before it is asked for.
mod move_preview;
pub use move_preview::MovePreview;

mod run_sync;
pub use run_sync::run_sync;

// Reaching an S3 bucket from what a device recorded about it, which both opening
// a Library and asking whether its bucket is there are built from.
mod s3;

mod server_key;
pub use server_key::ServerKey;

// The operating system's lock on a file, shared by `server_lock` and
// `staging_lock`.
mod lock_file;

mod server_lock;
pub use server_lock::ServerLock;

// Where a Library directory is built before it takes the name it is known by,
// shared by the two flows that build one.
mod staging;

// The hold that keeps a device to one of those two flows at a time.
mod staging_lock;

mod stored_master_key_file;
pub use stored_master_key_file::StoredMasterKeyFile;

// A loopback bucket for the cases that are not about S3: this crate's own, and
// behind the `stub-bucket` feature the command line's, which turns it on from
// its `[dev-dependencies]` only.
#[cfg(any(test, feature = "stub-bucket"))]
mod stub_bucket;
#[cfg(feature = "stub-bucket")]
pub use stub_bucket::stub_endpoint;

// A Google Drive holding what the loopback bucket holds, and a device of one
// thread's own to join a Library of it onto: for the desktop core's cases,
// which turn on the `stub-drive` feature from their `[dev-dependencies]` only.
#[cfg(any(test, feature = "stub-drive"))]
pub mod stub_drive;

mod the_library;
pub use the_library::TheLibrary;

mod unrenewed;
pub use unrenewed::Unrenewed;

// What this crate's own tests share: the Library they build to run against,
// in one place so that the state directory the environment names is set once
// for the whole binary, and the walk that renders a failure and everything
// beneath it into the line a panic carries.
#[cfg(test)]
mod testing;

// The cases over one grant per account on a device, opened by every Library
// that references it (spec: SA-8, SA-9).
#[cfg(test)]
mod account_tests;

// The cases over a catalog that could not be used, met through each of the
// calls that speak the fetch's vocabulary: one door each, so one case each.
#[cfg(test)]
mod catalog_refusal_tests;

// The cases over what an open found of the Keyring, met by each write run:
// one case each, since each run drops it on its own (spec: KL-15).
#[cfg(test)]
mod found_opening_tests;

// What a shell over this crate needs to name and would otherwise have to reach
// past it for: the values these calls take and hand back. The Recovery Code is
// what `create_library` produces, `MappingListing` is what `mappings` returns
// and a mapping is each one it carries, an Entry Path is what narrows a freeze
// or a fetch, the five outcomes are what the flows answer with, `RemoteHead` is
// what the look before a catch-up answers with, and a commit outcome is what
// two of the five carry to say the Library changed — with the
// Keyring repair it performed on the way, which KL-15 obliges a shell to
// surface, as it does the short Keyring a run that repaired nothing read
// through. The modification time and the Container kind are what a
// listing's rows carry, and the fetch's, the sync's, the freeze's and the
// catch-up's own refusals and the fetch's finding are what [`Error::Fetch`],
// [`Error::Sync`], [`Error::Freeze`], [`Error::CatchUp`] and
// [`EntryFetch::Surfaced`] carry — as do
// [`Error::LocalPathNotResolved`], [`Error::FileNotAdded`],
// [`Error::LocalFilesNotRead`] and [`Error::LocalFileNotOpened`], which are the
// fetch's vocabulary reported by something that fetched nothing: the first asked
// where a file belongs, the second was handed one, the third read a folder
// somebody had put a file in, and the fourth went to open the file this device
// had placed for an Entry. A shell branching on any of them has to be able to
// name it. The two Keyring refusals go with the
// commit's error for the same reason one layer down: a commit that could not
// read a replica, or could not put one back, carries why as a typed `cause`,
// and a shell holding one could not name that `cause` at all. The Passphrase is
// the one going the other way: every call that opens a Library takes a callback producing one,
// and the shell that reads a terminal is what produces it. The vocabulary a
// path is refused in goes the same way as the path: a shell turning text
// somebody typed into an Entry Path has to be able to say which part of the
// shape it failed (spec: EP-2), and that refusal already reaches a shell inside
// [`Error::MalformedStoragePrefix`] with no name to call it by. The format's
// own refusal goes with the flows' errors for the reason the Keyring refusals
// do: a fetch that could not open a Container carries it, and a shell telling
// "this build cannot read it" from "the object is not what it says" has to be
// able to name the variant that says so. The same holds one field further in:
// the values those variants carry are what a shell reads once it has matched
// one, so they are named here too. None of them belongs to this crate, and a
// shell printing one should not have to take a dependency on the layer that
// owns it — neither the command line nor the explorer's server does.
// `coffret_model::lowercase_hex` goes out for the same reason: it is the one
// spelling of the identifiers a shell writes down of its own, and a shell that
// spelled them by hand would drift from it.
// `LibraryId` and `LibraryName` go out because a shell names a Library by one
// of them (`LibraryRef`) and reads the other off what it opened, and
// `LibraryNameDefect` because it is what [`Error::InvalidLibraryName`]
// carries.
pub use coffret_format::{
    CborDecodeFailure, Error as FormatError, MalformedDetail, Purpose, RecoveryCode,
};
pub use coffret_model::{
    lowercase_hex, Btime, ContainerId, ContainerKind, ContentHash, DepositedAt, EntryNumber,
    EntryPath, Error as ModelError, Generation, LibraryId, LibraryName, LibraryNameDefect, Mtime,
    Passphrase, PathDefect, Redacted,
};
pub use coffret_model::{ControlObjectKind, ControlObjectName, ObjectRef};
pub use coffret_usecase::catch_up::{CatchUpOutcome, RemoteHead};
pub use coffret_usecase::commit::ControlObjectFault;
pub use coffret_usecase::commit::{
    CheckpointFailure, CommitError, CommitFailure, CommitOutcome, EntryRef, KeyringRepair,
    PendingChange, RebaseRule, RewrittenReplicas, ShortKeyring, UnrepairedReplica, UnusableReplica,
};
pub use coffret_usecase::delete::{
    DeleteError, DeleteOutcome, DeletePreview, DeleteSelection, PackRefusal, RebuiltPack,
    RefusedPack, Unverified,
};
pub use coffret_usecase::device_state::{
    LiveReservation, LiveReservations, Mapping, Reservation, ReservationId,
};
pub use coffret_usecase::fetch::{
    Cancellation, EntryFetch, EntryFetchOutcome, FetchError, FetchOutcome, KeptTally, Publication,
    Surfaced, UnheldParcel, UnheldReason,
};
pub use coffret_usecase::filter::{
    FilterAsk, FilterRow, FilterRowKind, LibraryFilter, NameQuery, MOST_FILTER_ROWS,
};
pub use coffret_usecase::freeze::{
    FileAndFolder, FreezeError, FreezeOutcome, FreezePreview, Lapse, Lapsed, SourceChange,
};
pub use coffret_usecase::prune::{
    PruneError, PruneOutcome, PruneRefusal, RefusedPiece, UnremovedRecord, UnremovedReplica,
    UnremovedSnapshotObject,
};
pub use coffret_usecase::rename::{
    RenameError, RenameOutcome, RenamePair, RenamePreview, RenameRefusal, RenamedPath,
};
pub use coffret_usecase::repack::{RepackError, RepackOutcome, RepackRefusal, RepackedPack};
pub use coffret_usecase::sync::{
    Disposal, RetainedKeyringReplicas, ScanScope, Settled, SyncError, SyncOutcome,
};
pub use coffret_usecase::{
    DescentError, LocalIoError, LocalOperation, Missing, RefusedRoot, Relocation,
    RelocationRefused, RootRefused, RootUnavailable,
};

/// The catalog's own refusal, under the name a shell reads it by.
///
/// [`Error::Index`] carries one, and so does
/// [`MappingListing::FromRefusedFile`]: a shell telling a layout this build
/// cannot open — and which layout it found — from a store that merely failed
/// has to be able to name the variant that says so.
pub use coffret_usecase::IndexError;

/// The Storage port's verdict, under the name a shell reads it by.
///
/// Every flow's refusal that says Storage failed carries one of these, and one
/// of them is not "Storage did not answer": a listing that outran the pages
/// this device reads of one was answered page by page, and a shell telling a
/// person what happened has to be able to tell that one apart from the rest.
/// Named for what it is about rather than as the port's bare `Error`, which
/// would collide with this crate's own.
pub use coffret_usecase::Error as StorageError;

/// What a gateway had in hand behind a [`StorageError`] it classified, which
/// several of that type's variants carry as their `source`.
///
/// Named here for the reason the values the flows' refusals carry are: a shell
/// that has matched one of those variants reads this next.
pub use coffret_usecase::GatewayFailure;

/// Where a run says what it is doing while it does it, and the no-op for a
/// caller with nowhere to show it.
///
/// Re-exported for the same reason the outcomes are: every flow here takes one,
/// so a shell calling one has to be able to name the type — and the terminal
/// renderer that implements it belongs to the shell, not to this crate.
pub use coffret_usecase::{ByteCount, Phase, Progress, Step, Unwatched, UNWATCHED};

/// The buffer a Recovery Code travels in, re-exported because
/// [`join_library`]'s callback returns one: a shell writing that callback has
/// to name the type, and it is this crate that put it in the signature.
pub use zeroize::Zeroizing;
