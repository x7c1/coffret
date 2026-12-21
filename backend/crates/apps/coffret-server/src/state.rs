use std::sync::Arc;

use anyhow::ensure;
use coffret_device::{
    Drops, EntryFetches, ExplorerFile, LibraryId, LibraryRef, LiveReservations, OpenLibrary,
};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::activity_log::ActivityLog;
use crate::adds::Adds;
use crate::allowance::Allowance;
use crate::api_error::{ApiError, WayBack};
use crate::delete::Deletes;
use crate::fill::Fills;
use crate::freeze::Freezes;
use crate::fronts_ahead::FrontsAhead;
use crate::lock::{Asked, Custody, Idle, KeyHandle, LockCause, UnlockPrompt};
use crate::moves::Moves;
use crate::pending_rows::PendingRows;
use crate::read_findings::ReadFindings;
use crate::reconnect::{Consent, DriveConsent, Reconnects};
use crate::refresh::{Catalog, Refreshes};
use crate::server_id::ServerId;
use crate::sync::Syncs;
use crate::unlocked::Unlocked;

/// One Library, and what serving it needs beyond it.
///
/// The Library itself is not a field here. It is behind a `Custody` cell, and
/// every piece of work that needs it asks this type's own `unlocked` for a
/// handle — both of them this crate's and neither of them exported, because
/// holding the Library is not something a caller outside here reaches into.
/// The Passphrase was spent at startup, and the keys it produced live from that
/// unlock until a lock ends them (spec: DK-1). Emptying that cell is the lock,
/// and nothing else in this value can keep a key alive past one; filling it
/// again with what the Passphrase reopened is the unlock, which only the
/// process the server runs in can do (see [`unlock`](Self::unlock)).
///
/// What is left beside the cell is either not the Library's secret or not the
/// Library at all. The name and the two identifying fields are what the
/// explorer shows, and they are held here rather than read through the cell so that a
/// locked server can still say which Library it is; the moment somebody was last
/// here is what decides when the cell is emptied without anybody asking
/// (spec: DK-4); and the run-tracking values are this process's own account of
/// work in flight — and of how far this device has got with the Library — gone
/// when the process is, and never uploaded (spec: LA-12).
///
/// Nothing in this value ever leaves it — no key, no ciphertext, no token
/// reaches a response — and what a browser is answered with is drawn from it a
/// request at a time.
pub struct ServerState {
    /// The Library's name, which is what the Activity panel shows: the one its
    /// catalog held when the server started, and `None` where nothing has
    /// named it yet — which is said as such, never with the Library's ID in
    /// the name's place.
    ///
    /// The Library's own and not this device's: every device holding the
    /// Library calls it the same (spec: FM-15). A person chose it, so it is
    /// never written into a diagnostic event (spec: EL-1).
    pub name: Option<String>,
    /// The Library this is (spec: FM-18).
    library_id: LibraryId,
    /// What this process calls itself, which every answer about work in flight
    /// carries.
    ///
    /// Not about the Library and not about this device: it is drawn from
    /// entropy as this value is built, and what it is for is telling one
    /// process's answers from the next's. The run numbers a page reads are true
    /// only of one process — each flow counts them from 1 — and a restart is an
    /// ordinary step here, since a server started from the command line is unlocked by
    /// starting it again (spec: DK-1). An unlock in place keeps it: the process
    /// and its runs are the same ones. See [`ServerId`] for why it is this value
    /// and not one that was already lying around.
    server: ServerId,
    /// Which provider the Library's Storage is, in the settings file's own word.
    ///
    /// The one thing about where a Library lives that a shell may show without
    /// reading the settings for itself: it names the provider and nothing about
    /// the account, the bucket, the folder, or the grant.
    provider: &'static str,
    /// The Library, open — until it is not, and then open again where the
    /// process this server runs in can take the Passphrase.
    custody: Custody,
    /// Said whenever the cell is filled again, so the idle lock waiting on a
    /// locked Library hears the unlock and is armed afresh from it.
    ///
    /// A `watch` rather than a notification, because what the waiter needs is
    /// never to miss one that landed between its last look and its wait: it
    /// subscribes, looks at the cell, and only then waits.
    unlocks: watch::Sender<()>,
    /// What wakes the desktop app's Passphrase window, where this server runs
    /// inside the app, and `None` for one started from the command line.
    prompt: Option<UnlockPrompt>,
    /// When somebody was last here, which is what the idle lock measures
    /// (spec: DK-4).
    ///
    /// Shared rather than owned outright, because every handle this state hands
    /// out writes the end of its own span on it and outlives the borrow that
    /// took it.
    idle: Arc<Idle>,
    /// Who is already fetching which Entry, so two readers wanting one page
    /// fetch it once.
    pub fetches: EntryFetches,
    /// Which folder is being brought over in the background, and how far it has
    /// got.
    ///
    /// State of this process rather than of the Library, exactly as
    /// [`fetches`](Self::fetches) is: it is about work in flight here, it is
    /// gone when the process is, and nothing in it is ever uploaded.
    pub fills: Fills,
    /// What the server has finished: every run of the four flows that ended,
    /// every folder a queue lost, every fetch a reader was refused other than
    /// on a peek or a read ahead or by a locked Library or an Entry the catalog does not hold — newest
    /// first, the oldest dropped past a fixed count save a failure the same
    /// work has not settled, and never more than a fixed ceiling
    /// (spec: LA-12).
    ///
    /// Shared with the four flows, which log each run as they publish its
    /// end, and held in memory alone like the rest of this process's account
    /// of its work: a server started afterwards answers with an empty log.
    pub activity: Arc<ActivityLog>,
    /// What the reads that arm no fill found — a read ahead's fetch finding the
    /// committed Keyring short, or a kept parcel not held — which no run's line
    /// carries, so the work answer carries it in its own `findings`
    /// (spec: LA-33).
    pub read_findings: ReadFindings,
    /// The adds this server is carrying in — a drop's or a **+**'s files and
    /// the run armed for them — with what each wrote on this device, so one a
    /// person stops can be undone (spec: LA-34, LA-36).
    ///
    /// The process's own, like the rest of its account of its work: a server
    /// started afterwards holds none.
    pub adds: Adds,
    /// How many reads of a listed folder's Container fronts are under way.
    ///
    /// State of this process in the sense [`fills`](Self::fills) is, and less:
    /// nothing a browser is told, only what a case waits on.
    pub fronts: FrontsAhead,
    /// Whether the mapped folders are being carried into the Library right now,
    /// and what the last run of that came to.
    ///
    /// The other half of [`fills`](Self::fills), going the other way, and device
    /// state in exactly the same sense. The two are separate because they are
    /// separate work over one Library and neither waits on the other: a folder
    /// being brought over and a dropped file being carried in can be happening at
    /// once, and a browser is told about both.
    pub syncs: Syncs,
    /// Which book is being packed into Packs right now, and what the last one
    /// came to.
    ///
    /// The third piece of background work, and device state in exactly the sense
    /// the other two are. It is apart from [`syncs`](Self::syncs) because it is
    /// the other way of carrying files in — one folder at a time, into Packs
    /// (spec: PK-7, PK-17), rather than the mappings entire one Container per
    /// file — and because a book being brought in must not be abandoned when
    /// something else is dropped.
    pub freezes: Freezes,
    /// What is being deleted from the Library right now, and what the last
    /// deletion came to.
    ///
    /// The fourth piece of background work, and device state in the sense the
    /// other three are. Apart from them because a deletion that rebuilds a Pack
    /// reads it whole and uploads its replacement (spec: PK-10), which is no
    /// shorter than packing a book.
    pub deletes: Deletes,
    /// The moves accepted and not yet ended, and the worker carrying them out.
    ///
    /// The fifth piece of background work. Apart from the others because a
    /// move uploads nothing and takes no Storage beyond its catch-up and its
    /// commit, and because what the explorer draws of it is every pending
    /// move at once, at its new place, rather than one run on record
    /// (spec: LA-31).
    pub moves: Moves,
    /// The one turn a sync, a freeze, a deletion and a move take at this
    /// device's pending rows, in the order they ask for it.
    ///
    /// The first three own those rows for the whole of a run and a second owner
    /// is refused rather than made to wait (spec: OC-2), and a move takes the
    /// same turn (spec: LA-31), so the four workers above queue here rather than
    /// refusing each other. See [`PendingRows`].
    pub pending_rows: PendingRows,
    /// What one request may bring, and how the room to take it is asked after.
    ///
    /// Here rather than in the Library, which puts no number on a file: these
    /// are one HTTP server's own budgets on what it reads off a socket in one go
    /// (spec: LA-9, LA-11, and [`Allowance`](crate::Allowance) for why those
    /// numbers). The router mounts the upload route with the first of them and
    /// the route itself keeps the rest.
    pub allowance: Allowance,
    /// How this device's catalog stands with the Library, and what stopped the
    /// last attempt to catch it up where one did.
    ///
    /// Device state in the sense the three above are — it is about this process
    /// and nothing in it is ever uploaded — and the one piece of it that is not
    /// about work somebody set going: it is what the server did to itself before
    /// it answered anything. A browser needs it because the alternative is
    /// reading an empty listing as an empty Library.
    pub catalog: Catalog,
    /// Who is catching the catalog up with the Library right now.
    ///
    /// Unlike the three above it this holds no account of what happened: a
    /// refresh answers the request that asked for it, so there is nobody left to
    /// tell afterwards. What is kept is only that one is running, so a second
    /// caller waits rather than replaying the same records beside it.
    pub refreshes: Refreshes,
    /// Whether a consent flow is waiting to renew the grant Storage is reached
    /// through, and what the last one came to.
    ///
    /// Device state in the sense the run-tracking values above are: about this
    /// process, and never uploaded. Nothing in it is a credential — the grant
    /// itself goes into the account's cache and nowhere else (spec: SA-6).
    pub reconnects: Reconnects,
    /// The drops the desktop app's window made by path, each held under its
    /// one-time handle until the import that names it takes it (spec: LA-26).
    ///
    /// State of this process and nothing else: a drop is held for minutes,
    /// in memory, and nothing in it is ever uploaded. A server the command line
    /// started holds none, since nothing there walks a drop.
    pub drops: Drops,
    /// How a consent flow is asked for, which is Google's own page everywhere
    /// but in a case.
    pub(crate) consent: Arc<dyn Consent>,
    /// The reservations a drop in this process is still writing into
    /// (spec: PK-17).
    ///
    /// The one the Library was opened with, kept here because a lock drops the
    /// open Library and an unlock opens another: every Library this server
    /// holds is handed this one, so a drop still landing on the handle it took
    /// before a lock stays live to the freezes and the resumption the next
    /// unlock runs.
    live: Arc<LiveReservations>,
    /// Where this device keeps its explorer's own state: which set of colours
    /// it is drawn in (spec: LA-38) and what its tree was last filtered by
    /// (spec: LA-43).
    ///
    /// The device's and not the Library's, and not this process's either: it
    /// is read from and written to the file each time it is asked about, so
    /// the next server — the desktop app's next launch — answers with the same
    /// choice.
    pub explorer: ExplorerFile,
}

impl ServerState {
    /// Serves the Library that was opened, under the name `name`, or under
    /// none where nothing has named it yet.
    pub fn new(name: Option<String>, library: OpenLibrary) -> Self {
        let live = Arc::clone(&library.live);
        let activity = Arc::new(ActivityLog::new());
        Self {
            name,
            library_id: library.library_id,
            server: ServerId::drawn(),
            provider: library.provider,
            custody: Custody::holding(library),
            unlocks: watch::Sender::new(()),
            prompt: None,
            idle: Arc::new(Idle::started()),
            fetches: EntryFetches::new(),
            fills: Fills::logging_to(Arc::clone(&activity)),
            fronts: FrontsAhead::new(),
            syncs: Syncs::logging_to(Arc::clone(&activity)),
            freezes: Freezes::logging_to(Arc::clone(&activity)),
            deletes: Deletes::logging_to(Arc::clone(&activity)),
            moves: Moves::logging_to(Arc::clone(&activity)),
            activity,
            read_findings: ReadFindings::new(),
            adds: Adds::new(),
            pending_rows: PendingRows::new(),
            allowance: Allowance::generous(),
            catalog: Catalog::new(),
            refreshes: Refreshes::new(),
            reconnects: Reconnects::new(),
            drops: Drops::new(),
            consent: Arc::new(DriveConsent),
            live,
            explorer: ExplorerFile::of_this_device(),
        }
    }

    /// Serves the same Library, keeping the explorer's own state — its
    /// appearance and its filter settings — in `file`.
    ///
    /// The binary never calls it: what it keeps them in is the file in this
    /// device's state directory. It exists so a case keeps them in a directory
    /// of its own rather than in the state of whoever runs it.
    pub fn keeping_explorer_state_in(mut self, file: ExplorerFile) -> Self {
        self.explorer = file;
        self
    }

    /// Serves the same Library, asking for consent through `consent`.
    ///
    /// The binary never calls it, for the reason it never calls
    /// [`within`](Self::within): what it ships asks through Google's own page
    /// ([`DriveConsent`]). It exists so a case can drive a reconnect to its end
    /// without a browser, a person, or Google's token endpoint.
    pub fn consenting_through(mut self, consent: Arc<dyn Consent>) -> Self {
        self.consent = consent;
        self
    }

    /// Serves the same Library, asking the process it runs in for the
    /// Passphrase through `prompt` once it has locked (spec: DK-1).
    ///
    /// What the desktop app's server is built with, through
    /// [`Launch`](crate::Launch). Without it the server is the command line's,
    /// whose locked refusal says to start it again.
    pub fn prompting_through(mut self, prompt: UnlockPrompt) -> Self {
        self.prompt = Some(prompt);
        self
    }

    /// Serves the same Library within a different allowance.
    ///
    /// The binary never calls it: what it serves within is the one
    /// [`Allowance::generous`] states, and a server whose budgets came from
    /// somewhere else would be a server nobody could reason about from the
    /// constants. It exists so a case can reach a budget at all, which is the
    /// reason [`Allowance`] is a value rather than three constants.
    pub fn within(mut self, allowance: Allowance) -> Self {
        self.allowance = allowance;
        self
    }

    /// The open Library, or the refusal a locked one owes every caller that
    /// needs a key (spec: DK-2).
    ///
    /// Asked once at the top of each piece of work and held for the whole of it.
    /// That is what makes an operation whole rather than half: whoever has a
    /// handle finishes with it however the lock lands, and whoever asks after
    /// the cell was emptied does nothing at all.
    ///
    /// And this is where somebody being here is recorded (spec: DK-4), because
    /// this is the one door every piece of work that needs the Library's keys
    /// goes through. Presence is not "a request arrived" — the explorer asks what
    /// this server is doing several times a second while a reader is open, and
    /// an open tab is not a person at the keyboard. It is somebody wanting the
    /// Library itself: a page turned, a folder listed, a file dropped. A route
    /// added later inherits that by needing a key, and one that needs no key is
    /// silent here because it never asks.
    ///
    /// What is recorded is the whole span of that work and not the moment it
    /// began: the [`KeyHandle`] marks it at both ends and the stretch between
    /// them counts as well, so a piece of work that takes longer than the idle
    /// interval defers the lock rather than being shut out by it.
    pub(crate) fn unlocked(&self) -> Result<KeyHandle, ApiError> {
        let library = self
            .custody
            .unlocked()
            .ok_or_else(|| ApiError::locked(self.way_back()))?;
        Ok(KeyHandle::taken(library, Arc::clone(&self.idle)))
    }

    /// The open Library for a look that needs no key, or the same refusal
    /// [`unlocked`](Self::unlocked) gives while it is locked (spec: DK-2).
    ///
    /// The one door that does not record somebody being here. What goes
    /// through it is the explorer asking, on a timer and when its tab comes back
    /// to the front, whether the Library has a head this device has not caught
    /// up with — object names and nothing a key opens — and an open tab asking
    /// that is not a person wanting the Library: were it activity, a window
    /// left open would keep the keys unlocked for as long as it stayed open
    /// (spec: DK-4).
    ///
    /// Refused while locked all the same, because the Storage it asks is
    /// reached through the open Library, and that goes with the keys.
    ///
    /// The explorer's kept filter settings go through it too: they need no
    /// key, so they are not activity, and they are refused while locked
    /// because a name typed to filter the tree says what the Library holds
    /// (spec: LA-43).
    pub(crate) fn unlocked_unattended(&self) -> Result<Arc<OpenLibrary>, ApiError> {
        self.custody
            .unlocked()
            .ok_or_else(|| ApiError::locked(self.way_back()))
    }

    /// Locks the Library, and it is locked by the time this returns, giving no
    /// reason: asked afterwards why it is locked, it says nothing (spec: DK-4).
    ///
    /// For a lock whose making this server does not vouch for. The idle
    /// interval running out locks through [`lock_because`](Self::lock_because)
    /// instead, which says so.
    pub fn lock(&self) {
        self.custody.lock(None);
    }

    /// Locks the Library for `cause`, which it says when asked what it is doing
    /// until the next unlock (spec: DK-4).
    ///
    /// A Library already locked keeps the reason it was locked for.
    pub fn lock_because(&self, cause: LockCause) {
        self.custody.lock(Some(cause));
    }

    /// Holds the Library open again, with what the Passphrase has just
    /// reopened — the move a lock is the inverse of (spec: DK-1).
    ///
    /// Only the process this server runs in calls it, with a Library it opened
    /// from a Passphrase taken in a prompt of its own (spec: DK-10): no route
    /// carries a Passphrase, and none reaches here.
    ///
    /// A Library already open is left as it is and what was handed in is
    /// dropped at once, which wipes its keys (spec: DK-7): two unlocks under way
    /// together end with one set of keys, the first to arrive. A Library that
    /// is not the one this server serves is refused, whatever it is called —
    /// a shell reopens by the ID it was given, and one handing over another
    /// Library would have this server answering for one Library with
    /// another under its identity.
    ///
    /// Once it has taken the Library the idle lock is armed afresh, so the
    /// interval is counted from this moment (spec: DK-4).
    ///
    /// What the reopened Library is handed is this server's record of the
    /// drops still landing, in place of the empty one it was opened with: a
    /// drop that took its handle before the lock is still live (spec: PK-17).
    pub fn unlock(&self, mut library: OpenLibrary) -> anyhow::Result<Unlocked> {
        ensure!(
            library.library_id == self.library_id,
            "{} reopened is no longer the one this server was started for; quit the app and \
             open it again",
            self.the_library(),
        );
        library.live = Arc::clone(&self.live);
        if !self.custody.unlock(library) {
            return Ok(Unlocked::Already);
        }
        self.unlocks.send_replace(());
        Ok(Unlocked::Now)
    }

    /// Waits until the Library is held open again, and returns at once where
    /// it already is.
    pub(crate) async fn until_unlocked(&self) {
        // Subscribed before the cell is looked at, so that an unlock landing
        // between the look and the wait is one the wait has already been told
        // of.
        let mut unlocks = self.unlocks.subscribe();
        while !self.holds_library() {
            // The sender is this value's own and lives as long as it does, so
            // it cannot have gone while this borrows it.
            if unlocks.changed().await.is_err() {
                return;
            }
        }
    }

    /// Asks the process this server runs in to take the Passphrase again, and
    /// says whether anybody was there to ask.
    pub(crate) fn ask_for_passphrase(&self) -> Asked {
        self.prompt
            .as_ref()
            .map_or(Asked::Unheard, UnlockPrompt::ask)
    }

    /// Where a locked server takes the Passphrase again, which is what its
    /// refusal tells the owner.
    pub(crate) fn way_back(&self) -> WayBack {
        match self.prompt {
            Some(_) => WayBack::InTheApp,
            None => WayBack::ByStartingAgain,
        }
    }

    /// Whether this device still holds the Library open (spec: DK-1).
    ///
    /// It takes no key handle, which is the point of it: this records no
    /// presence and defers no lock (spec: DK-4). Public for the desktop app,
    /// which asks it before offering a Passphrase window nobody needs.
    pub fn holds_library(&self) -> bool {
        self.custody.holds()
    }

    /// Why this device holds the Library locked: `None` while it is open, and
    /// `None` while it is locked for a cause nobody said (spec: DK-4).
    ///
    /// It takes no key handle, for the reason
    /// [`holds_library`](Self::holds_library) takes none.
    pub fn locked_by(&self) -> Option<LockCause> {
        self.custody.locked_by()
    }

    /// The Library this is: for the one route that answers while locked, and
    /// for a shell that reopens the Library by it to unlock it in place
    /// (spec: FM-18).
    pub fn library_id(&self) -> LibraryId {
        self.library_id
    }

    /// The Library as a sentence names it: by its name, or — where nothing
    /// has named it yet — said to have none, and by its ID as its ID.
    pub fn the_library(&self) -> String {
        let which = match &self.name {
            Some(name) => LibraryRef::named(name.as_str()),
            None => LibraryRef::Id(self.library_id),
        };
        which.the_library().to_string()
    }

    /// Which provider it is on, for the same route and the same reason.
    pub(crate) fn provider(&self) -> &'static str {
        self.provider
    }

    /// What this process calls itself, for the answers that carry it.
    pub(crate) fn server(&self) -> &str {
        self.server.as_str()
    }

    /// Records that somebody is here (spec: DK-4).
    ///
    /// Called by the watcher each time it is armed — the moment this server
    /// begins serving, and the moment of every unlock after a lock — which is
    /// where each interval is counted from. Every piece of work that needs the
    /// Library records itself instead, at both ends of its span, through the
    /// handle [`unlocked`](Self::unlocked) hands it.
    pub(crate) fn seen(&self) {
        self.idle.seen();
    }

    /// When that last was, which is now while a piece of work still holds the
    /// Library.
    pub(crate) fn last_seen(&self) -> Instant {
        self.idle.last_seen()
    }

    /// How many pieces of work hold the Library right now (spec: DK-4).
    pub(crate) fn holds_open(&self) -> usize {
        self.idle.holds()
    }
}
