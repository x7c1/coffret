//! Control objects: the framing every kind of Library bookkeeping shares.
//!
//! A control object is a 44-byte plaintext header and one AEAD message: the
//! payload, encrypted under the purpose key of the header's kind, with the whole
//! header as associated data and the header's random nonce. Journal records,
//! Keyring replicas, and Index Snapshots — ordinary and activation — differ only
//! in their kind byte, their purpose key, and the fields inside the payload map;
//! a future kind is a new kind byte and a new info string, not a new framing.
//!
//! What an object is stored *as* is its kind, and it rides in the authenticated
//! header. What it is stored *for* is its
//! [`ControlObjectName`](coffret_model::ControlObjectName), which the framing
//! only checks against the header through FM-12's admission table: one name form
//! covers the whole control-head chain, so a name determines no kind.
//!
//! This module owns the framing and one payload field, `master_key_epoch`, which
//! every control object carries whatever its kind. The rest of a payload is the
//! kind's own schema: [`journal_record`] is FM-15's; [`snapshot_manifest`] and
//! [`snapshot_piece`] are FM-16's, beside [`index_snapshot`], the whole form of
//! a Snapshot that FM-16 replaces and a reader still takes; and [`keyring`] is
//! FM-17's — each a module of its own beside the framing rather than inside it.
//!
//! The whole forms are a whole Snapshot, which checkpoints wrote before
//! manifests and a reader still takes, and a record naming one Keyring tuple,
//! which commits wrote before segments and a reader still takes. Their
//! encoders and decoders sit in modules of their own ([`index_snapshot`], and
//! `journal_record`'s `whole_keyring`), so that once no Library needs reading
//! in them they go in one piece.
//!
//! What those schemas share sits here as well: the map a Container is recorded
//! with, which an addition and a Snapshot's `containers` element spell
//! identically; the map one Entry is recorded with, which they share the same
//! way; and the CBOR readers that name the field a payload went wrong at.
//!
//! That entry map holds the same values a Container's own meta section does, and
//! all but three of its fields are the same fields — but a record and a Snapshot are
//! the catalog, so where FM-9 says `captured_path`, `captured_mtime`, and
//! `captured_btime` about one immutable object, they say `path`, `mtime`, and
//! `btime` about the Library as it stands. They carry FM-9's `captured_path`
//! too, beside `path` wherever the two differ: the name the Container recorded
//! is one a rename does not move, and the catalog keeps it so a device can name
//! both without opening the Container.

mod cbor;
mod snapshot_parts;
mod wire_catalog_entry;
mod wire_container;
mod wire_keyring_segment;

mod ceiling;
pub use ceiling::{max_control_object_len, max_control_object_len_at};

mod decode;
pub use decode::decode_control_object;

mod decoded_object;
pub use decoded_object::DecodedControlObject;

mod encode;
pub use encode::encode_control_object;

mod encode_request;
pub use encode_request::ControlEncodeRequest;

mod encoded_object;
pub use encoded_object::EncodedControlObject;

mod header;
pub use header::ControlHeader;

mod index_snapshot;
pub use index_snapshot::{decode as decode_index_snapshot, encode as encode_index_snapshot};

mod index_snapshot_payload;
pub use index_snapshot_payload::IndexSnapshotPayload;

mod snapshot_activation;
pub use snapshot_activation::SnapshotActivation;

mod snapshot_manifest;
pub use snapshot_manifest::{
    assemble as assemble_snapshot, decode_checkpoint, encode as encode_index_snapshot_manifest,
    DecodedCheckpoint, IndexSnapshotManifest, PieceReference,
};

mod snapshot_piece;
pub use snapshot_piece::{
    decode as decode_snapshot_piece, digest as snapshot_piece_digest,
    encode as encode_snapshot_piece, SnapshotPiece,
};

mod journal_record;
pub use journal_record::{
    decode as decode_journal_record, decode_segmented as decode_segmented_journal_record,
    encode as encode_journal_record, encode_segmented as encode_segmented_journal_record,
};

mod keyring;
pub use keyring::{
    decode as decode_keyring, encode as encode_keyring, set_digest as keyring_set_digest,
};

mod payload;
pub use payload::ControlPayload;

#[cfg(test)]
mod adversarial_length_tests;
#[cfg(test)]
mod rejection_tests;
#[cfg(test)]
mod round_trip_tests;

#[cfg(test)]
mod testing;
