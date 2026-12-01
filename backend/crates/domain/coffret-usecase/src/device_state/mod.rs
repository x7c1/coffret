//! What only this device knows about the Library it catalogs.
//!
//! The [`Index`](crate::Index) holds two kinds of state side by side. One is
//! the catalog of the whole Library, identical on every enrolled device and
//! carried by an Index Snapshot. The other is this: how this device maps the
//! Library onto its own folders (spec: EP-9), which Entries it has actually put
//! on disk (spec: EP-10), what it has spooled and uploaded but not yet
//! committed (spec: OC-2), which parcels of the Containers it read it still
//! holds (spec: PK-21), which dropped files wait to be packed
//! (spec: PK-17), the Key Envelope of each current Container, copied from
//! the committed Keyring so that a fetch opens it without reading the Keyring
//! again (spec: KL-19), and the pieces of the Index Snapshot it last wrote or
//! adopted, with the ranges the catalog has changed in since, so that a
//! checkpoint rewrites only those (spec: FM-16).
//!
//! None of it is ever uploaded, and a restore leaves all of it untouched
//! (spec: CK-7). That separation is the point: a laptop mapping `albums/` and a
//! desktop mapping `books/` restore the same catalog from one Snapshot and keep
//! their own answers to "where is it on disk" and "did I ever have it".

mod attempted_slot;
pub use attempted_slot::AttemptedSlot;

mod batch_id;
pub use batch_id::BatchId;

mod device_time;
pub use device_time::DeviceTime;

mod held_parcel;
pub use held_parcel::HeldParcel;

mod committed_envelopes;
pub use committed_envelopes::CommittedEnvelopes;

mod kept_envelope;
pub use kept_envelope::KeptEnvelope;

mod verified_replica;
pub use verified_replica::VerifiedReplica;

mod kept_piece;
pub use kept_piece::KeptPiece;

mod kept_piece_list;
pub use kept_piece_list::KeptPieceList;

mod kept_pieces;
pub use kept_pieces::KeptPieces;

mod local_entry;
pub use local_entry::LocalEntry;

mod local_entry_state;
pub use local_entry_state::LocalEntryState;

mod local_observation;
pub use local_observation::LocalObservation;

mod mapping;
pub use mapping::Mapping;

mod piece_list_defect;
pub use piece_list_defect::PieceListDefect;

mod pending_row;
pub use pending_row::PendingRow;

mod live_reservation;
pub use live_reservation::LiveReservation;

mod live_reservations;
pub use live_reservations::LiveReservations;
pub(crate) use live_reservations::{LiveSince, NONE_LIVE};

mod reservation;
pub use reservation::Reservation;

mod reservation_claim;
pub use reservation_claim::ReservationClaim;

mod reservation_id;
pub use reservation_id::ReservationId;

mod root_identity;
pub use root_identity::RootIdentity;

mod root_marker_id;
pub use root_marker_id::{MalformedRootMarkerId, RootMarkerId};

mod spool_state;
pub use spool_state::SpoolState;
