//! What every name form spells, admits, and refuses.

use super::*;
use crate::format_integer::MAX_FORMAT_INTEGER;
use crate::testing::generation;

/// Every control-object kind, so a pairing the admission table leaves out
/// is a pairing a test still visits.
const ALL_KINDS: [ControlObjectKind; 5] = ControlObjectKind::ALL;

/// A piece digest: 64 lowercase hex characters.
const PIECE_DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn piece(number: u64) -> ControlObjectName {
    ControlObjectName::index_snapshot_piece(generation(number), PIECE_DIGEST)
        .expect("64 lowercase hex characters are a piece digest")
}

fn keyring(index: u16, count: u16) -> ControlObjectName {
    ControlObjectName::keyring_replica(
        generation(12),
        "a1b2",
        ReplicaPosition::new(index, count).expect("the position is valid"),
    )
    .expect("a lowercase hex digest is a valid one")
}

// FM-12: control objects are named `head-<generation>.cfrt`,
// `idx-<generation>.cfrt`,
// `key-<generation>-<set_digest>-r<index>-of-<count>.cfrt`, and
// `piece-<generation>-<digest>.cfrt`.
#[test]
fn names_match_the_forms_the_rule_defines() {
    assert_eq!(
        ControlObjectName::head(generation(4)).to_string(),
        "head-4.cfrt"
    );
    assert_eq!(
        ControlObjectName::index_snapshot(generation(4)).to_string(),
        "idx-4.cfrt"
    );
    assert_eq!(keyring(1, 3).to_string(), "key-12-a1b2-r1-of-3.cfrt");
    assert_eq!(piece(4).to_string(), format!("piece-4-{PIECE_DIGEST}.cfrt"));
    assert_eq!(piece(4).piece_digest(), Some(PIECE_DIGEST));
    assert_eq!(piece(4).generation(), generation(4));
}

// FM-12, FM-13: the successor of a head takes the head's generation plus 1,
// whichever kind ends up winning the slot.
#[test]
fn the_successor_of_a_head_is_the_next_generation() {
    assert_eq!(
        ControlObjectName::successor_of(generation(4))
            .expect("generation 4 has a successor")
            .to_string(),
        "head-5.cfrt"
    );
    let result = ControlObjectName::successor_of(generation(MAX_FORMAT_INTEGER));
    assert!(
        matches!(result, Err(Error::GenerationOutOfRange { .. })),
        "expected the last generation to name no successor, got {result:?}"
    );
}

// FM-12: every form round-trips, so a name written by one device is read
// back to the same values by another.
#[test]
fn every_form_round_trips() {
    let names = [
        ControlObjectName::head(Generation::FIRST),
        ControlObjectName::head(generation(MAX_FORMAT_INTEGER)),
        ControlObjectName::index_snapshot(generation(9)),
        keyring(0, 1),
        keyring(2, 3),
        piece(0),
        piece(MAX_FORMAT_INTEGER),
    ];
    for name in names {
        assert_eq!(
            ControlObjectName::parse(&name.to_string()).expect("a name's own text parses back"),
            name
        );
    }
}

// FM-12: heads and Index Snapshots use replica index 0, count 1.
#[test]
fn single_written_forms_report_replica_zero_of_one() {
    for name in [
        ControlObjectName::head(generation(1)),
        ControlObjectName::index_snapshot(generation(1)),
        piece(1),
    ] {
        assert_eq!(name.replica(), ReplicaPosition::SINGLE);
        assert_eq!(name.replica().index(), 0);
        assert_eq!(name.replica().count(), 1);
        assert_eq!(name.set_digest(), None);
    }
}

// FM-12: the admission table — `head-` admits a Journal record or an
// activation Index Snapshot, `idx-` only an ordinary Index Snapshot, `key-`
// only a Keyring replica, `piece-` only a piece of an Index Snapshot.
#[test]
fn each_name_form_admits_exactly_the_kinds_the_table_lists() {
    let admitted: [(ControlObjectName, &[ControlObjectKind]); 4] = [
        (
            ControlObjectName::head(Generation::FIRST),
            &[
                ControlObjectKind::Journal,
                ControlObjectKind::ActivationSnapshot,
            ],
        ),
        (
            ControlObjectName::index_snapshot(Generation::FIRST),
            &[ControlObjectKind::IndexSnapshot],
        ),
        (keyring(0, 1), &[ControlObjectKind::Keyring]),
        (piece(0), &[ControlObjectKind::IndexSnapshotPiece]),
    ];
    for (name, kinds) in admitted {
        for kind in ALL_KINDS {
            assert_eq!(
                name.admits(kind),
                kinds.contains(&kind),
                "{name} and {kind:?}"
            );
        }
    }
}

#[test]
fn a_keyring_replica_name_carries_its_digest() {
    assert_eq!(keyring(0, 1).set_digest(), Some("a1b2"));
}

#[test]
fn names_outside_the_forms_are_rejected() {
    let names = [
        "head-4",       // no extension
        "head-.cfrt",   // no generation
        "head-04.cfrt", // a second spelling of generation 4
        "head-4x.cfrt", // not a number
        "head--4.cfrt", // signed, in effect
        // FM-19: digits spelling a generation this format does not carry name
        // no object, so they are refused the way a leading zero is.
        "head-9223372036854775808.cfrt",
        "log-4.cfrt",               // not a role coffret writes
        "key-12-a1b2-r1-of.cfrt",   // no replica count
        "key-12-a1b2-r1-to-3.cfrt", // not the `of` separator
        "key-12-a1b2-1-of-3.cfrt",  // no `r` on the index
        "piece-4.cfrt",             // no digest
        "piece-04-ab.cfrt",         // a second spelling of generation 4
        "0011.cfrt",                // a Container, not a control object
    ];
    for name in names {
        match ControlObjectName::parse(name) {
            // The error quotes the name as it was presented, so a log says
            // which of the candidates was rejected.
            Err(Error::MalformedObjectName { name: reported }) => {
                assert_eq!(reported, name, "the error should quote {name}");
            }
            other => panic!("{name} should not parse, got {other:?}"),
        }
    }
}

// FM-12: a name whose shape is a replica's but whose digest field is not the
// lowercase hex token is a Keyring replica with a corrupt field, not an object
// of some other form. A reader scanning Storage acts differently on the two,
// so the two refusals stay apart.
#[test]
fn a_replica_name_with_a_bad_digest_is_refused_for_the_digest() {
    let names = [
        ("key-12-zz-r1-of-3.cfrt", "zz"),     // not hex
        ("key-12-A1B2-r1-of-3.cfrt", "A1B2"), // not lowercase
        ("key-12--r1-of-3.cfrt", ""),         // no digest at all
    ];
    for (name, digest) in names {
        match ControlObjectName::parse(name) {
            Err(Error::InvalidSetDigest { digest: reported }) => {
                assert_eq!(reported, digest, "the error should quote {name}'s digest");
            }
            other => panic!("{name} should be refused for its digest, got {other:?}"),
        }
    }
}

// FM-12: a piece's name carries the 64 lowercase hex characters of a
// BLAKE3-256 digest and nothing else, so one piece has one name; a name shaped
// like a piece's with any other digest is refused for the digest.
#[test]
fn a_piece_name_with_a_bad_digest_is_refused_for_the_digest() {
    let short = &PIECE_DIGEST[..62];
    let upper = PIECE_DIGEST.to_uppercase();
    let names = [
        (format!("piece-4-{short}.cfrt"), short.to_owned()),
        (format!("piece-4-{upper}.cfrt"), upper.clone()),
        ("piece-4-.cfrt".to_owned(), String::new()),
        (
            format!("piece-4-{PIECE_DIGEST}-r0-of-1.cfrt"),
            format!("{PIECE_DIGEST}-r0-of-1"),
        ),
    ];
    for (name, digest) in names {
        match ControlObjectName::parse(&name) {
            Err(Error::InvalidPieceDigest { digest: reported }) => {
                assert_eq!(reported, digest, "the error should quote {name}'s digest");
            }
            other => panic!("{name} should be refused for its digest, got {other:?}"),
        }
    }
}

// FM-12: a replica index outside its count names no replica, whatever the
// rest of the name says.
#[test]
fn a_name_with_an_inconsistent_replica_position_is_rejected() {
    let result = ControlObjectName::parse("key-12-a1b2-r3-of-3.cfrt");
    assert!(
        matches!(
            result,
            Err(Error::InvalidReplicaPosition { index: 3, count: 3 })
        ),
        "expected replica 3 of 3 to be rejected, got {result:?}"
    );
}

// FM-12: every head's and every ordinary Snapshot's name carries the prefix a
// caller asks Storage for it by, and no other form's does — so a listing by
// those prefixes misses neither and turns up nothing else a Library writes.
#[test]
fn heads_and_snapshots_carry_their_own_prefixes() {
    for generation_number in [0, 1, 7, MAX_FORMAT_INTEGER] {
        let head = ControlObjectName::head(generation(generation_number)).to_string();
        assert!(
            head.starts_with(ControlObjectName::HEAD_NAME_PREFIX),
            "{head}"
        );
        assert!(
            ControlObjectName::names_a_head_or_index_snapshot(&head),
            "{head}"
        );

        let snapshot = ControlObjectName::index_snapshot(generation(generation_number)).to_string();
        assert!(
            snapshot.starts_with(ControlObjectName::INDEX_SNAPSHOT_NAME_PREFIX),
            "{snapshot}"
        );
        assert!(
            ControlObjectName::names_a_head_or_index_snapshot(&snapshot),
            "{snapshot}"
        );
    }
    let replica = keyring(1, 3).to_string();
    let piece = piece(4).to_string();
    assert!(
        piece.starts_with(ControlObjectName::INDEX_SNAPSHOT_PIECE_NAME_PREFIX),
        "{piece}"
    );
    assert!(!ControlObjectName::names_a_head_or_index_snapshot(&piece));
    for prefix in [
        ControlObjectName::HEAD_NAME_PREFIX,
        ControlObjectName::INDEX_SNAPSHOT_NAME_PREFIX,
    ] {
        assert!(!replica.starts_with(prefix), "{replica}");
    }
    assert!(!ControlObjectName::names_a_head_or_index_snapshot(&replica));
}

// A name that only starts like a head's or a Snapshot's is neither: the prefix
// narrows a listing, and the whole name is what says what an object is for.
#[test]
fn a_name_that_only_starts_like_a_head_or_snapshot_s_names_neither() {
    for name in [
        "head-",
        "head-.cfrt",
        "head-04.cfrt",
        "head-4",
        "head-x.cfrt",
        "idx-",
        "idx-04.cfrt",
        "idx-4.txt",
    ] {
        assert!(
            !ControlObjectName::names_a_head_or_index_snapshot(name),
            "{name}"
        );
    }
}

// FM-3, FM-12: every role a commit and a catch-up read starts with its role's
// prefix, every such prefix is among the ones a caller lists control objects
// by, and no Container's name starts with any of them — so walking those
// prefixes lists every control object those runs read and no Container. A
// piece's prefix is no Container's either, and starts no other role's name.
#[test]
fn every_control_object_name_starts_with_one_of_the_listed_prefixes() {
    for name in [
        ControlObjectName::head(generation(7)),
        ControlObjectName::index_snapshot(generation(7)),
        keyring(1, 3),
    ] {
        let spelled = name.to_string();
        assert!(spelled.starts_with(name.name_prefix()), "{spelled}");
        assert!(
            ControlObjectName::NAME_PREFIXES.contains(&name.name_prefix()),
            "{spelled}"
        );
    }
    assert_eq!(
        ControlObjectName::NAME_PREFIXES,
        [
            ControlObjectName::HEAD_NAME_PREFIX,
            ControlObjectName::INDEX_SNAPSHOT_NAME_PREFIX,
            ControlObjectName::KEYRING_REPLICA_NAME_PREFIX,
        ],
    );
    let mut sorted = ControlObjectName::NAME_PREFIXES;
    sorted.sort_unstable();
    assert_eq!(sorted, ControlObjectName::NAME_PREFIXES, "in byte order");

    let piece = piece(7);
    assert_eq!(
        piece.name_prefix(),
        ControlObjectName::INDEX_SNAPSHOT_PIECE_NAME_PREFIX
    );
    assert!(!ControlObjectName::NAME_PREFIXES.contains(&piece.name_prefix()));
    for prefix in ControlObjectName::NAME_PREFIXES {
        assert!(!piece.to_string().starts_with(prefix), "{piece}");
    }

    let container = ContainerId::from_bytes([0xab; 16]).object_name();
    assert!(!container.starts_with(ControlObjectName::INDEX_SNAPSHOT_PIECE_NAME_PREFIX));
    for prefix in ControlObjectName::NAME_PREFIXES {
        assert!(!container.starts_with(prefix), "{container}");
        assert!(
            !prefix.as_bytes()[0].is_ascii_hexdigit(),
            "{prefix} could start a Container's name"
        );
    }
}
