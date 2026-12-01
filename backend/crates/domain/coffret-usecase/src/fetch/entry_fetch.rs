use coffret_model::EntryPath;

use crate::commit::ShortKeyring;
use crate::fetch::surfaced::Surfaced;
use crate::fetch::unheld_parcel::UnheldParcel;

/// What one run of [`fetch_entry`](super::fetch_entry) came to.
///
/// Four answers rather than a count, because a run of one Entry has exactly
/// four things it can have done, and each is a different thing for a caller to
/// do next. Placing it is the answer a reader waited for. Finding it already
/// materialized is the same availability at no cost. Declining it is the finding
/// EP-11 will not let a run keep to itself — the file is not there, the run
/// succeeded, and the reason has to travel with the answer. And stopping is
/// what a caller that cancelled hears: the run asked for no further parcel
/// (spec: PK-21).
///
/// There is no "the Container is now fetched" among them, and that is the point
/// of PK-16: the unit read is the parcel, so what is on the device afterwards is
/// the parcels read and the Entries they covered — never a claim about the rest
/// of the Container (spec: PK-22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryFetch {
    /// The Entry's file is on disk at its mapped path, verified, stamped with
    /// the Entry's own modification time, and recorded as this device's own
    /// materialization (spec: EP-10, EP-11).
    Placed,
    /// This device already had the file, and its own materialization record
    /// still matches what is on disk — so the file *is* the Entry and there was
    /// nothing to fetch (spec: EP-10, EP-11).
    AlreadyPresent,
    /// The run declined to place the Entry, with the reason (spec: EP-11).
    Surfaced(Surfaced),
    /// The caller cancelled before a parcel the Entry needed was asked for, so
    /// it is not placed (spec: PK-21).
    ///
    /// Only a caller that handed the run a
    /// [`Cancellation`](super::Cancellation) hears this. The parcels read
    /// before it are held, and whatever they covered may already be placed —
    /// [`EntryFetchOutcome::alongside`] says which.
    Cancelled,
}

/// What one run of [`fetch_entry`](super::fetch_entry) came to, and what it
/// noticed about the Library on the way.
///
/// The verdict is [`EntryFetch`]'s four answers. Beside it are the things a run
/// of one Entry can notice or do that are not about that Entry: the committed
/// Keyring's replica sets, where the run read them and had to step over a
/// position to reach a valid replica (spec: KL-5, KL-15) — a reader that only
/// ever opens files would otherwise never hear of it, since a fetch writes
/// nothing and repairs nothing; the Entries the parcels it read placed besides
/// (spec: PK-16); and the kept parcels it found were not held after all
/// (spec: PK-21).
#[derive(Debug, Clone)]
pub struct EntryFetchOutcome {
    /// What became of the Entry.
    pub fetch: EntryFetch,
    /// The finding about the committed Keyring, where the run read some of its
    /// replicas and had to step over a position of them (spec: KL-15).
    ///
    /// A run reads replicas in two places: its catch-up, if it moves the
    /// catalog, reads the segments that became live and keeps their
    /// envelopes; and opening the Container reads the live segments only
    /// where this device keeps no envelope for it (spec: KL-19). The
    /// catch-up's finding is carried whatever becomes of the Entry, and where
    /// both read, the graver of the two is. `None` where neither stepped over
    /// a position, including a run that read no replica at all.
    pub short: Option<ShortKeyring>,
    /// The other Entries placed out of the parcels the run read or held, in
    /// stream order (spec: PK-16).
    ///
    /// A parcel is read whole, so the Entries inside it come with the one asked
    /// for, and those this device would place anyway are placed. A caller
    /// counting what is on disk counts these too.
    pub alongside: Vec<EntryPath>,
    /// The parcels this device's record said it held and did not — gone, or no
    /// longer authenticating — each read again from Storage (spec: PK-21).
    pub unheld: Vec<UnheldParcel>,
}

impl EntryFetchOutcome {
    /// The verdict alone, with nothing noticed beside it: no finding about the
    /// Keyring, no other Entry placed, no parcel found unheld.
    ///
    /// A run that noticed something sets the matching field on the value this
    /// returns — the finding of its catch-up included, whatever the verdict
    /// (spec: KL-15, KL-19).
    pub fn of(fetch: EntryFetch) -> Self {
        Self {
            fetch,
            short: None,
            alongside: Vec::new(),
            unheld: Vec::new(),
        }
    }
}
