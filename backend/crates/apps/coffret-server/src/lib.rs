//! What the browser-based explorer reads a Library through.
//!
//! A shell, exactly as the command line is one. Every question it answers is a
//! call on `coffret-device` — what folders the Library has, what one of them
//! holds, and the plaintext of one Entry — so the browser and the terminal read
//! the same Library rather than two readings of it. No flow, no layout, and no
//! decision about where a Library lives is made here.
//!
//! # What the browser is told, and what it is not
//!
//! Three answers, all keyed by Entry Path: the folder tree, one folder's
//! immediate children, and one Entry's bytes. Nothing else crosses the
//! boundary — no key, no ciphertext, no Storage token, no grant — and Storage is
//! never listed on a browser's behalf. What the file route serves is plaintext
//! on this device's own disk: the file the mappings put the Entry at, fetched
//! into place first where this device did not already have it (spec: EP-9,
//! EP-10, EP-11).
//!
//! And one answer that is not about the Library at all. Fetching an Entry the
//! device does not have starts a [fill](Fills) of the folder around it, in the
//! background, because whoever opened page one is going to read page two; the
//! work route says how far that has got. It is device state — work in
//! flight, gone when the process is, never uploaded.
//!
//! Something goes the other way as well, and in two shapes. Files dropped onto a
//! folder land in it and arm a [sync](Syncs), which is the gesture a person
//! makes at a file manager followed by the command they would have typed. A
//! dropped folder the person chose to add as a Pack is a book being brought in,
//! and that arms a [freeze](Freezes) of exactly the files the drop wrote instead
//! (spec: PK-17): the pages go up once, as Packs, rather than as one Container
//! per page — which is what keeps a scanned book from costing hundreds of
//! Storage objects and hundreds of provider calls to open again.
//!
//! And one question that is about the Library and reaches Storage for no bytes:
//! [the refresh](refresh_catalog) replays the Journal records this device has
//! not seen into its catalog (spec: CK-9). The server asks it once as it starts,
//! and again whenever somebody presses refresh — never on a timer. Without it a
//! device that has just joined would serve an empty Library for as long as the
//! process ran, and one another device has committed past would serve the
//! Library as it was.
//!
//! The Passphrase is spent at startup, before anything is bound. A
//! Library that is not on this device, a Passphrase that does not open it, and a
//! grant that has run out are all refused there — with the same words the
//! command line uses, because they are the same refusals — rather than becoming
//! a server that answers every request with a failure.
//!
//! The startup catch-up is the one thing at that stage that is *not* fatal.
//! Reading what the Index already holds needs no Storage at all, and a server
//! that refused to start over an unreachable bucket would take the offline half
//! of the explorer down with the online half.
//!
//! # What one request may cost
//!
//! The Library puts no number on a file: an Entry larger than a Pack's size
//! target becomes a Pack of its own rather than a file refused (spec: PK-3),
//! and nothing in the format, the flows, or the catalog says otherwise. This
//! server does not inherit that openness, and must not: what it has that the
//! Library has not is a socket, on which somebody who is not the explorer can
//! send whatever they like for as long as they like.
//!
//! So it has an allowance of its own, and it is the server's rather than the
//! Library's: three budgets on what one upload request may bring (spec: LA-9),
//! and a question before each part about whether the volume still has room for
//! it (spec: LA-11). Why those numbers and not others is [`Allowance`]. A
//! request that passes one of them is stopped where it stands (spec: LA-10),
//! and the part it stopped at leaves nothing: those bytes were going to a
//! scratch name, and no half file ever appears under a final one
//! (spec: EP-11).
//!
//! The other half of the same posture is what goes out. A file is handed to the
//! response as an open reader rather than read into memory first, so answering
//! for a five-gigabyte Entry costs this process what answering for a page does.
//! Both halves are the same rule: what this server holds at once is bounded by
//! its own design, not by what the Library happens to contain.
//!
//! # From the unlock to the lock
//!
//! What that unlock produced lives until a lock ends it, and not until the
//! process ends. A device holds the Master Key locked or unlocked (spec: DK-1),
//! and a process that stays up is exactly where the difference matters: somebody
//! who walks away from their machine would otherwise leave something that opens
//! the whole Library for as long as it runs.
//!
//! So the keys are behind one cell, and emptying it is the lock.
//! [`lock_when_idle`] empties it because nobody has wanted the Library for the
//! configured interval — a page, a listing, a file, and not an open tab asking
//! what the server is doing — which is a policy parameter the binary takes
//! rather than a constant of this crate (spec: DK-4); stopping the server ends
//! its hold on the keys as well. Once the cell is empty, the work that already
//! had the keys finishes with them and what comes after is refused, saying that
//! the Passphrase is required and nothing partially done (spec: DK-2) — a
//! refusal of its own kind, because being locked is the owner's own state
//! rather than somebody else being turned away.
//!
//! One thing the server does renew without being started again is the grant
//! Storage is reached through. A Drive grant runs out — every seven days for a
//! consent screen in testing — and the account's key it is cached under is one
//! the open Library already holds (spec: KD-12), so a reconnect runs the
//! consent flow inside the server and asks for no Passphrase
//! ([`Reconnects`]).
//!
//! And the way back is an unlock in place, which takes the Passphrase again and
//! fills the cell with what it reopened (spec: DK-1) — but never over a route.
//! A Passphrase typed into the explorer's page would be a Passphrase carried
//! through one, a boundary this product has deliberately not crossed; it is
//! taken from a prompt that does not echo (spec: DK-10), in the desktop app's
//! own window rather than the explorer's page (spec: DK-1). The explorer can
//! ask this server to put that window in front (`POST /api/unlock`), which
//! carries nothing but the asking. A server started from the command line has
//! no such prompt, so it is unlocked by starting it again, and says so. Past
//! the idle interval, how long a device stays unlocked is the user's own choice
//! (spec: DK-9).
//!
//! # Who is answered
//!
//! The binary binds `127.0.0.1` and nothing else, because a port on another
//! interface would be this Library's plaintext offered to whoever else is on the
//! network. But reaching the socket is not what makes somebody the owner of the
//! Library, and it never was: the owner's own browser runs other people's pages,
//! and a page can aim a request at a loopback port without ever reading the
//! answer — which is enough to start a sync, or to write bytes into a mapped
//! folder.
//!
//! So every request is authorized, reads and mutations alike, against one
//! [`Admission`]. The server draws a key as it starts and
//! writes it into the Library's own directory, owner-only
//! ([`ServerKey`](coffret_device::ServerKey)); a caller shows it in a header of
//! this server's naming, and shows a `Host` naming where this server actually
//! is. The boundary is therefore the operating system's file permissions — which
//! is where it always belonged — rather than the address of a socket. What the
//! explorer is served behind reads that file and puts the header on what it
//! forwards, so the key stays on this device and never reaches a page.
//!
//! # A library and a binary
//!
//! The router is a value ([`router`]) over a state ([`ServerState`]) and an
//! [`Admission`] rather than something the binary builds inline, so a case can
//! drive it as the service it is — no socket, no port to be free, and no
//! ordering between cases.
//!
//! Starting a server is a value too ([`Launch`]): the command line and the
//! desktop app open a Library and bind its socket through the same steps in
//! the same order, and differ only in how they ask for the Passphrase and where
//! they say what happened.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod activity_log;
pub use activity_log::{ActivityLog, Ended, Logged, Queue};

mod adds;
pub use adds::{AddId, Adds, StoppedAdd};

mod allowance;
pub use allowance::Allowance;

mod api_error;

mod authorize;
pub use authorize::{Admission, SERVER_KEY_HEADER};

mod classify;

mod moves;
pub use moves::{move_pairs, refusals_of, MoveRun, MoveStatus, Moves, PendingMove};

mod delete;
pub use delete::{
    delete_target, DeleteReport, DeleteRun, DeleteStatus, Deletes, RefusedPack, Target,
};

mod displaced;
pub use displaced::Displaced;

// Where this crate's tests turn a literal into an Entry Path, in one place so
// that a mistyped fixture is reported as the fixture mistake it is.
#[cfg(test)]
mod entry_paths;

mod entry_query;

mod fill;
pub use fill::{fill_folder, queue_folder, Declined, FillRun, FillStatus, Fills};

mod finding;
pub use finding::Finding;

mod folder;
pub use folder::Folder;

mod fronts_ahead;
pub use fronts_ahead::FrontsAhead;

mod freeze;
pub use freeze::{freeze_folder, resume_reserved, Book, FreezeRun, FreezeStatus, Freezes};

mod latest;
pub use latest::Latest;

mod launch;
pub use launch::{Launch, Serving};

mod left_behind;
pub use left_behind::remove_left_behind;

mod lock;
pub use lock::{lock_when_idle, LockCause, LockDto, UnlockPrompt};

mod pending_rows;
pub use pending_rows::{PendingRows, TurnTaker};

mod refresh;
pub use refresh::{catch_up_at_startup, refresh_catalog, Catalog, Refreshes, Standing};

mod reconnect;
pub use reconnect::{Consent, ConsentFlow, DriveConsent, Reconnect, Reconnects};

mod read_findings;
pub use read_findings::{Found, ReadFindings};

mod reported;
pub use reported::Reported;

mod router;
pub use router::router;

mod routes;

// What this process calls itself, so that a browser can tell one server's
// answers from the next's across a restart.
mod server_id;

mod state;
pub use state::ServerState;

mod stopping;
pub use stopping::Stop;

mod sync;
pub use sync::{arm_sync, SyncRun, SyncStatus, Syncs};

mod timestamp;

mod unlocked;
pub use unlocked::Unlocked;

// The progress port with a browser behind it, which the sync and the freeze
// report through.
mod watched;
