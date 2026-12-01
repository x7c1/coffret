//! Turning what a device recorded about a Library into the things a flow runs
//! on.
//!
//! A sync, a freeze, and a fetch each take a store, a catalog, and the keys of
//! one Master Key epoch, and each takes this device's own disk as well: the two
//! that scan want the spool to write into and the mapped folders to read, and
//! the fetch wants the folders it places into. None of them knows which
//! provider the Library is on or whose filesystem it is reading, spooling onto,
//! and placing into, and none of them should: this module is the one place the
//! settings file's answer — and the device's own disk — becomes a concrete
//! gateway.

use std::path::PathBuf;
use std::sync::Arc;

use coffret_format::ParcelLen;
use coffret_local_fs::UnixFs;
use coffret_model::{LibraryId, LibraryName, MasterKeyEpoch};
use coffret_usecase::device_state::LiveReservations;
use coffret_usecase::fetch::FetchMemory;
use coffret_usecase::filter::FilterMemory;
use coffret_usecase::{Index, LibraryKeys, LocalTrash, ObjectStore, UnknownBirths};

use crate::drive_grant::DriveGrant;

mod run;
pub use run::open_library;
#[cfg(test)]
pub(crate) use run::open_library_through;

// The Library's name as it is opened, and the move of a directory an earlier
// build named after it to the one its ID names (spec: FM-15, LA-8).
mod named;
pub use named::move_to_its_id;

mod store;

// What the open's own catch-up found, waiting for a run to say it (spec: KL-15).
mod found_opening;
pub use found_opening::FoundOpening;

/// One Library, open on this device.
///
/// The unlocked Master Key is not among the fields, and that is deliberate:
/// what the flows need from it is [`LibraryKeys`], which is derived once here,
/// so the key itself has one owner and one lifetime rather than being carried
/// through every call that might want a key derived from it (spec: DK-9).
pub struct OpenLibrary {
    /// The Library's Storage, whichever provider it is on.
    pub store: Arc<dyn ObjectStore>,
    /// The device-local catalog of this Library.
    pub index: Arc<dyn Index>,
    /// This device's own disk, as the three flows that read and write it ask
    /// for it: the spool, the mapped folders, and the places a local writer
    /// puts a file.
    ///
    /// One per open Library rather than one per run, because it holds nothing:
    /// every call names the path it is about. It is the concrete gateway here
    /// and a capability everywhere above, which is what lets a flow be driven
    /// over a disk that refuses on request.
    pub local_fs: Arc<UnixFs>,
    /// The trash a sync, a fetch, a move and a deletion discard a departed
    /// file into, and the one that removes the folders those discards empty
    /// and the scratches a writer that is gone left (spec: EP-15, OC-8).
    ///
    /// [`local_fs`](Self::local_fs) itself wherever a Library is opened for a
    /// person — the desktop's own trash — and a field of its own so that a
    /// test driving a whole server can hand it a trash that never reaches the
    /// desktop it runs on: a run there would otherwise put its fixtures into
    /// the developer's trash, and fail wherever that trash refuses them.
    pub trash: Arc<dyn LocalTrash>,
    /// What this Master Key epoch's Containers are sealed and opened with.
    pub keys: LibraryKeys,
    /// Where encrypted Containers wait until they are uploaded.
    pub spool: PathBuf,
    /// Where the parcels a fetch read are kept (spec: PK-21).
    pub parcel_dir: PathBuf,
    /// How long a parcel is: the register's value, provisionally 32 MiB
    /// (spec: PK-19).
    ///
    /// A field rather than the constant read where it is used, so that a test
    /// driving a whole server can have a Pack of a few megabytes be several
    /// parcels long.
    pub parcel_len: ParcelLen,
    /// The Library this is (spec: FM-18).
    pub library_id: LibraryId,
    /// The Library's name, as its catalog held it when it was opened, or the
    /// copy kept beside it where the catalog could not say (spec: FM-15).
    ///
    /// `None` for a Library nothing has named yet. A person chose it, so
    /// nothing records it in a diagnostic event (spec: EL-1).
    pub name: Option<LibraryName>,
    /// The Master Key epoch [`keys`](Self::keys) belongs to.
    pub epoch: MasterKeyEpoch,
    /// Which provider the Library's Storage is, in the settings file's own word.
    ///
    /// The one thing about where a Library lives that a shell may show without
    /// reading the settings for itself: it names the provider and nothing about
    /// the account, the bucket, the folder, or the grant. It is carried here so
    /// that opening a Library reads those settings once.
    pub provider: &'static str,
    /// The grant [`store`](Self::store) reaches Drive through, and `None` for
    /// a Library on any other provider.
    ///
    /// Held so that a process that stays up can renew an expired grant without
    /// the Passphrase it has already spent; [`DriveGrant`] says why holding it
    /// adds nothing a lock has to end.
    pub grant: Option<DriveGrant>,
    /// The files this device placed into a mapped folder with no birth time of
    /// their own — what [`add_file`](Self::add_file) writes — so that the sync
    /// or freeze that carries them in records none for them (spec: FM-9,
    /// EP-11).
    ///
    /// Held here, with the open Library, because the scan it is for is the one
    /// the drop arms a moment later; [`UnknownBirths`] says what is forgotten
    /// with it.
    pub births: Arc<UnknownBirths>,
    /// What this device's Entry fetches keep between them where they answer
    /// from the catalog as it stands: the listing the last catch-up walked, the
    /// committed key table, and the fronts of the Containers read
    /// (see [`FetchMemory`]).
    ///
    /// Held here, beside the keys, because it goes when they do: a lock drops
    /// the open Library and this with it, so a locked device holds no key table
    /// and an unlocked one reads the Keyring again (spec: DK-2, DK-4). A
    /// command line that fetches once never fills it.
    pub fetch_memory: FetchMemory,
    /// What the filter keeps between requests: every Entry Path normalized
    /// once, and the last answer it gave, for as long as the catalog stands
    /// where it stood (see [`FilterMemory`]).
    ///
    /// Held here for the reason [`fetch_memory`](Self::fetch_memory) is: a
    /// lock drops it with the open Library, and the first filter after the
    /// unlock reads the names again.
    pub filter_memory: FilterMemory,
    /// The reservations a drop in this process is still writing into, which
    /// no freeze decides (spec: PK-17).
    ///
    /// Shared rather than owned: a server that is locked and unlocked again
    /// hands the Library it reopened the one it had, so a drop still landing
    /// on the handle it took before the lock stays live to the freezes the
    /// new handle runs ([`LiveReservations`] says why it is never written
    /// down).
    pub live: Arc<LiveReservations>,
    /// What the catch-up this open ran found of the committed Keyring,
    /// waiting for the first catch-up or fetch over this Library to say it
    /// (see [`FoundOpening`]; spec: KL-15).
    pub found_opening: FoundOpening,
}

#[cfg(test)]
mod tests;
