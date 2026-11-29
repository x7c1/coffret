//! The digest a piece is named by (spec: FM-12, FM-16, KD-4).

use ciborium::Value;
use coffret_model::{ContainerKind, EntryLocation, EntryNumber};

use super::{digest, encode, SnapshotPiece};
use crate::control::testing::{
    container_id, deposited_at, entry, epoch, master_key, raw_body, summary, with_raw_body,
};
use crate::control::ControlPayload;
use crate::error::Error;
use crate::purpose::Purpose;
use crate::purpose_key::PurposeKey;

fn piece() -> SnapshotPiece {
    SnapshotPiece::new(
        vec![summary(0x40, ContainerKind::Pack)],
        vec![
            located(0, "albums/a.jpg", 0, 10),
            located(1, "albums/b.jpg", 10, 20),
        ],
    )
    .expect("a fixture holds a piece")
}

fn located(number: u32, path: &str, offset: u64, size: u64) -> EntryLocation {
    EntryLocation {
        container_id: container_id(0x40),
        entry_number: EntryNumber::new(u64::from(number)).expect("every u32 is an entry number"),
        entry: entry(path, offset, size),
        deposited_at: deposited_at(0x40, number),
    }
}

fn name_key(master: u8) -> PurposeKey {
    PurposeKey::derive(
        &coffret_model::MasterKey::from_bytes([master; coffret_model::MasterKey::BYTE_LEN]),
        Purpose::IndexSnapshotPieceName,
    )
}

fn payload() -> ControlPayload {
    encode(&piece(), epoch(2)).expect("a piece encodes")
}

// FM-12, FM-16: a piece's digest is 64 lowercase hex characters, and one
// content has one: the same piece digests the same however many times, and
// spelled with its map's keys in another order it digests the same too, since
// a reader takes any valid CBOR spelling (spec: FM-9).
#[test]
fn one_content_has_one_digest() {
    let key = PurposeKey::derive(&master_key(), Purpose::IndexSnapshotPieceName);
    let stated = digest(&key, &payload()).expect("a piece digests");
    assert_eq!(stated.len(), 64);
    assert!(stated
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(digest(&key, &payload()).expect("a piece digests"), stated);

    let mut reordered = raw_body(&payload());
    reordered.reverse();
    let respelled = with_raw_body(epoch(2), Value::Map(reordered));
    assert_ne!(respelled.body, payload().body, "the spelling changed");
    assert_eq!(digest(&key, &respelled).expect("a piece digests"), stated);
}

// KD-4, FM-16: the digest is keyed under a key derived from the Master Key,
// so the Storage provider cannot confirm a guess at a piece's content, and a
// new Master Key — a rotation's — names the same content differently.
#[test]
fn the_digest_is_keyed_by_the_master_key() {
    let under_one = digest(&name_key(0x01), &payload()).expect("a piece digests");
    let under_another = digest(&name_key(0x02), &payload()).expect("a piece digests");
    assert_ne!(under_one, under_another);

    let mut unkeyed = Vec::new();
    ciborium::into_writer(
        &ciborium::from_reader::<Value, _>(payload().body.as_slice()).expect("the body is CBOR"),
        &mut unkeyed,
    )
    .expect("the body encodes");
    assert_ne!(
        coffret_model::lowercase_hex::encode(blake3::hash(&unkeyed).as_bytes()),
        under_one,
        "the digest is not the plain hash of the content"
    );
}

// KD-4: the piece-name key is used for nothing else, and nothing else is used
// for it.
#[test]
fn a_key_of_another_purpose_digests_nothing() {
    let key = PurposeKey::derive(&master_key(), Purpose::ControlIndexSnapshotPiece);
    let result = digest(&key, &payload());
    assert!(
        matches!(
            result,
            Err(Error::WrongPurposeKey {
                expected: Purpose::IndexSnapshotPieceName,
                actual: Purpose::ControlIndexSnapshotPiece,
            })
        ),
        "{result:?}"
    );
}

// FM-16: a piece holds at least one Entry, and the Containers it lists are the
// ones its Entries belong to.
#[test]
fn a_piece_is_its_entries_and_their_containers() {
    assert!(matches!(
        SnapshotPiece::new(vec![summary(0x40, ContainerKind::Pack)], Vec::new()),
        Err(Error::PieceWithoutEntries)
    ));
    assert!(matches!(
        SnapshotPiece::new(
            vec![
                summary(0x21, ContainerKind::OneFile),
                summary(0x40, ContainerKind::Pack)
            ],
            vec![located(0, "albums/a.jpg", 0, 10)],
        ),
        Err(Error::PieceContainerUnreferenced { container: 0 })
    ));
    assert!(matches!(
        SnapshotPiece::new(Vec::new(), vec![located(0, "albums/a.jpg", 0, 10)]),
        Err(Error::SnapshotEntryWithoutContainer { entry: 0, .. })
    ));
    assert!(matches!(
        SnapshotPiece::new(
            vec![summary(0x40, ContainerKind::Pack)],
            vec![
                located(0, "albums/a.jpg", 0, 10),
                located(0, "albums/b.jpg", 0, 10)
            ],
        ),
        Err(Error::SnapshotNamesOneEntryTwice { entry: 1, .. })
    ));
}
