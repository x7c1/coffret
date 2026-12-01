//! Carrying the Library into the folders on this device.
//!
//! [`sync`](crate::sync) goes one way — a folder on this device becomes
//! Containers another device can open — and this is the same journey read
//! backwards: Containers another device committed become files in the folders
//! this device maps. It is the second of the two ways a device materializes an
//! Entry, and EP-10 names them together for that reason: uploaded it, or fetched
//! it into place.
//!
//! The sequence, and the rule each step answers to:
//!
//! 1. **Catch up** (spec: CK-9, RV-1). Bring the Index to the Library's head
//!    from the newer of two starting points, its own state or the newest valid
//!    checkpoint, and replay the Journal after it. On a device that has never
//!    seen this Library that is a restore followed by a replay, which is what
//!    lets a second enrolled device fetch with an empty catalog; neither step
//!    opens a Container, because a record carries what the Containers it adds
//!    hold (spec: CP-11, RV-5). A fetch that cannot read the head fails rather
//!    than serving a catalog it knows may be stale. Then every file this device
//!    placed whose Entry a rename has given another path is relocated to follow
//!    it, as a sync does before its scan, so the steps below find each one
//!    where its Entry stands (spec: EP-10).
//! 2. **Translate Entry Paths into local paths** (spec: EP-9). Each mapping
//!    says where a subtree's Entry Paths would go locally, and the request's
//!    prefix narrows that — it intersects the mappings rather than replacing
//!    them, because a mapping is what makes a local path exist at all. Between
//!    them the mappings partition the namespace: a top-level mapping represents
//!    its subtree and the Library-root mapping represents the remainder.
//! 3. **Decide, per Entry, whether this device may write there** (spec: EP-10,
//!    EP-11, EP-14). A fetch places a file only where the local state is one the
//!    device can vouch for: nothing there at all, or its own materialization
//!    record still matching the file on disk. The question is asked by
//!    descending the mapped root the way step 7 writes into it, so this is also
//!    where a folder that is not a folder of that root is met. Whether the root
//!    is the folder its mapping was recorded against is *not* asked here: this
//!    look writes nothing, and a root may be read from, whatever its identity
//!    says. That question travels with the placement in step 7, where it costs
//!    the whole mapping rather than one Entry (spec: EP-13). Everything else is
//!    a finding — a path carrying the name reserved for the device's own
//!    management area (spec: EP-14), a file this device never placed, one it
//!    placed and no longer recognizes, a deletion it witnessed, a folder on the
//!    way with a shape no file can be placed through — reported and left
//!    untouched, and the run goes on to the next Entry. Nothing is skipped
//!    quietly, which is the same posture EP-4 takes about never silently
//!    selecting one of two files.
//! 4. **Open the committed Keyring** (spec: KL-1, KL-3, KL-6, KL-20, RV-2,
//!    RV-3). The caught-up checkpoint names the live Keyring segments, and one
//!    valid replica of each carries that segment's key table; their union is
//!    the Library's. A replica that does not open, or whose key table is not
//!    the one its name promises, is stepped over: a degraded set still serves a
//!    fetch. A segment no replica of answers is the loss RV-7 names and stops
//!    the run.
//! 5. **Fetch each Container once** (spec: PK-16, FM-15). A folder fetch
//!    reads each Container it needs whole — every parcel at once, which PK-16
//!    allows — however many of its Entries are wanted, pulled under the
//!    policy's [`RetryPolicy`](crate::RetryPolicy) and decoded as it arrives:
//!    a Pack is sized in gigabytes (spec: PK-5), so nothing here holds more
//!    than a transfer buffer and one chunk of plaintext. The BLAKE3 of what
//!    arrives is checked against what the Journal record recorded, which is a
//!    claim about the whole object and so is decided once the last byte has
//!    passed and before anything becomes visible.
//! 6. **Verify** (spec: FM-1, FM-2, FM-3, FM-4, FM-5, FM-6, FM-7, FM-8, FM-9,
//!    KD-2, FM-14, CP-11). The Container Key comes out of the envelope the
//!    Keyring maps this Container to, every chunk is authenticated before any of
//!    its bytes reach a file, and each wanted Entry's plaintext hash is then
//!    compared against what the Index says the current Entry hashes to.
//!    Authenticity says the bytes are a coffret object; that comparison says
//!    they are the committed content *this catalog names*.
//! 7. **Place** (spec: EP-4, EP-10, EP-11, EP-13). The mapped root is opened
//!    first and its marker read through that open handle and held against the
//!    identity the mapping recorded, so a root that is not the folder the
//!    mapping was recorded against is refused before a single component is
//!    descended — costing its own mapping and nothing else, and reaching the
//!    caller as one entry in [`FetchOutcome::refused`] rather than one per
//!    Entry. The destination folder is descended to from that root one
//!    component at a time, refusing to pass through anything that is not a real
//!    folder of that root ([`LocalPlace::descend`]); the bytes then go to a
//!    scratch *in that open folder*, are flushed to the device, get the Entry's
//!    own modification time, and are renamed onto the final name, so a reader
//!    never sees a partial or unverified file. The Entry is then marked present,
//!    which is what puts the file inside the sync flow's scope from here on.
//!
//!    The descent is not decoration. An Entry Path comes from another enrolled
//!    device and says nothing about the shape of this device's disk, so a
//!    component that is an ordinary folder there may be a symbolic link out of
//!    the mapped root here — and a writer that joined the components onto the
//!    root would follow it and place bytes somewhere the Library never pointed.
//!    EP-4 refuses a path this device cannot materialize rather than inventing a
//!    place for it, and EP-11 places bytes only where the device can vouch for
//!    what is there; the scan side keeps the mirror of the same discipline by
//!    not following links out of a mapped folder (spec: EP-8).
//!
//! # One Entry, by its parcels
//!
//! [`fetch_entry`] is the same journey with step 5 done differently. A reader
//! that wants one page out of an unfetched book must not wait for the gigabyte
//! around it, and it does not have to: a Container says where everything in it
//! is before any of it arrives, so the front of the object plus the parcels
//! that one Entry overlaps is the whole read (spec: FM-2, FM-9, PK-16, PK-19).
//! The parcels are kept on the device and never asked of Storage again, and the
//! other Entries they wholly cover are placed as they pass (spec: PK-21). Every
//! other step is the folder fetch's — the catch-up, the mappings, the mapped
//! root vouching for itself (spec: EP-13), the vouching for what already stands
//! at the local path (spec: EP-11), the Keyring, the scratch and the rename. A
//! refused root is the one verdict that lands differently: a caller that asked
//! for one Entry has no other mapping to carry on with, so the refusal fails the
//! call as [`FetchError::RefusedRoot`] rather than being reported and stepped
//! over (spec: EP-13).
//!
//! A process that fetches many Entries over one catalog hands [`fetch_entry`] a
//! [`FetchMemory`], and the catch-up is then the one step it skips: the run
//! answers from the catalog as it stands, which its owner keeps current, and
//! takes the listing, the committed key table and the Container's front from
//! what the memory keeps wherever they are still true. Nothing in the spec asks
//! a fetch to catch up first — CK-9 and RV-1 say how a catalog is caught up,
//! not when — and a stale catalog shows itself, where it shows at all, as a
//! refusal [`FetchError::may_mean_catalog_stale`] recognizes, for the owner to
//! catch up and ask again.
//!
//! What holds over parcels is per-chunk authentication for the bytes that
//! arrive (spec: FM-5, FM-8) and each placed Entry's plaintext hash against the
//! catalog before the file becomes visible (spec: CP-11, EP-11). The object's
//! own hash is a claim about every byte of it, and is held only by a read of
//! every byte (spec: PK-22).
//!
//! [`KeptParcels`] is where the parcels are kept and how long one is, and
//! [`let_go_parcels`] is the letting go a run that changed the current set
//! without reading a parcel — a deletion, a catch-up — calls afterwards
//! (spec: PK-21). [`sweep_unnamed_parcels`] discards the parcel files no row
//! names, once, as a server opens the Library, and [`tally_kept_parcels`] says
//! how many parcels the device keeps and how many bytes they take.
//!
//! [`fetch_folders`] and [`fetch_entry`] are the whole of the public surface
//! that moves bytes. The steps are private because none of them is a state a
//! caller may stop at: a Container read and not placed is scratches, and a
//! file written and not marked present is one no later run would recognize as
//! this device's own.
//!
//! [`read_fronts`] is the one step taken early on its own: a Container's front
//! is the same read whichever Entry is wanted, names none of them, and is only
//! kept in a [`FetchMemory`] — so a process can read the fronts of a folder's
//! Containers as somebody lists it, and the fetch after that reads parcels
//! alone (spec: FM-2, PK-16, PK-20). It places nothing.
//!
//! [`local_path_of`] and [`local_place_of`] expose step 2 for a single Entry,
//! and move nothing. The first answers where a file belongs for display and
//! collision checks; the second keeps the mapped root and validated relative
//! location separate for a confined read (spec: EP-8, EP-9). Both use the same
//! translation a fetch performs before placing the file.
//!
//! [`local_path_for`], [`local_place_for`], and [`local_folder_for`] are that
//! same step asked of a path the Library holds no Entry at, which is what
//! something *adding* a file has to ask: where a file dropped into a folder
//! goes, and which folder on this device the folder somebody is looking at even
//! is. They are here rather than wherever such a writer lives for the reason
//! above — one rule, one implementation — and they move nothing either.
//!
//! [`LocalPlace`] is what both readers and writers ask for. Their confinement
//! needs the mapped root and the components below it kept apart, so each access
//! descends rather than handing a joined string to a filesystem. It is public,
//! with [`DescentError`] and [`BelowRootError`], because the explorer taking a
//! dropped file into a mapped folder is the second writer into these folders
//! and must not grow a second reading of EP-4 and EP-11. What the descent hands
//! back is a [`Destination`](crate::Destination) of the
//! [`Destinations`](crate::Destinations) capability — the folder held open — and
//! that capability is where every call on a filesystem behind step 7 lives.
//!
//! What is deliberately not here. **Resuming** an interrupted parcel read from
//! the bytes it had already verified — a parcel that did not arrive whole is
//! asked for again whole (spec: PK-21) — and reading ahead past the parcels an
//! Entry needs, which is the reader's own scheduling rather than anything about
//! what a read means. **Restoring** a file whose deletion this device
//! witnessed, which is an explicit operation exactly as propagating a deletion
//! is on the sync side. **A download cache** beyond the placed files and the
//! parcels kept until their Entries are placed. **Keyring repair**
//! (spec: KL-11, KL-13): a degraded set is read through here and never repaired
//! — a repair is a write, and it belongs to the flow about to make one
//! ([`commit_batch`](crate::commit::commit_batch)). What a fetch does about one
//! is say it, on its outcome as well as in the log, because a device that only
//! reads is otherwise the last to hear (spec: KL-15). And MIME detection,
//! thumbnails, and the explorer's connection itself.

mod cancellation;
pub use cancellation::Cancellation;

mod container;

// The handle a Container is read through, and the lookup by name where the
// catalog's no longer opens (spec: FM-3, FM-15).
mod container_object;

// What a run opens its Containers with: the envelopes this device keeps, or the
// committed key table it reads where it keeps none (spec: KL-19).
mod container_keys;

mod decoding;

mod entry_fetch;
pub use entry_fetch::{EntryFetch, EntryFetchOutcome};

mod entry_request;
pub use entry_request::FetchEntryRequest;

mod entry_run;
pub use entry_run::fetch_entry;

mod fetch_error;
pub use fetch_error::{FetchError, FetchResult};

mod fetch_memory;
pub use fetch_memory::FetchMemory;

mod fetch_outcome;
pub use fetch_outcome::FetchOutcome;

mod fetch_request;
pub use fetch_request::FetchRequest;

mod fronts_ahead;
pub use fronts_ahead::read_fronts;

mod fronts_request;
pub use fronts_request::FrontsRequest;

mod kept_parcels;
pub use kept_parcels::KeptParcels;

mod kept_tally;
pub use kept_tally::{tally_kept_parcels, KeptTally};

mod let_go;
pub use let_go::let_go_parcels;

mod local_place;
pub use local_place::LocalPlace;

mod local_folder;
pub use local_folder::LocalFolder;

mod never_cancelled;
pub use never_cancelled::{NeverCancelled, NEVER_CANCELLED};

// One piece of a Container's plaintext and where it stands, the arithmetic
// every walk of a stream shares.
mod opened_piece;

mod parcel_read;

mod placement;

mod publication;
pub use publication::Publication;

// What every read of a Container in one run is made against, which is the same
// five things whichever of the two ways it is read.
mod reading;

mod run;
pub use run::fetch_folders;

mod scatter;

// What an attempt wrote before it knew it would succeed, gone however it ends.
mod scratch_guard;

mod select;

mod storage_reads;

mod surfaced;
pub use surfaced::Surfaced;

mod target;

mod translate;
pub use translate::{
    local_folder_for, local_path_for, local_path_of, local_place_for, local_place_of,
};
pub(crate) use translate::{reaching, relative_below};

mod unheeded;
pub use unheeded::{Unheeded, UNHEEDED};

mod unheld_parcel;
pub use unheld_parcel::UnheldParcel;

mod unheld_reason;
pub use unheld_reason::UnheldReason;

mod unnamed_parcels;
pub use unnamed_parcels::sweep_unnamed_parcels;

// The keys one epoch's Containers are opened with, and what the operating system
// refused, are shared with the [`sync`](crate::sync) that goes the other way.
// The descent's own refusal is the `Destinations` capability's vocabulary and is
// re-exported for the same reason: a caller of `LocalPlace::descend` reaches for
// the rest of the fetch's words here, and a caller of `LocalPlace::look` — or
// of anything the folder a descent left open hands out — for the narrower half
// of them.
pub use crate::below_root_error::BelowRootError;
pub use crate::descent_error::DescentError;
pub use crate::library_keys::LibraryKeys;
pub use crate::local_operation::LocalOperation;
// What became of a file that waited to follow a rename of its Entry, shared
// with the sync that relocates the same files (spec: EP-10).
pub use crate::relocate::{Relocation, RelocationRefused};

/// How much of a transfer is held at once.
///
/// The bytes are handed to the chunk reader as they arrive rather than
/// accumulated, so this is a transfer buffer and nothing else: what a fetch
/// spends is this, one chunk of plaintext, and the file handles it is writing —
/// never the object, which for a Pack is measured in gigabytes (spec: PK-5).
/// Both ways of reading a Container spend the same, because both read one that
/// does not fit in memory.
const TRANSFER_BUFFER: usize = 128 * 1024;
