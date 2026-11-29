//! What the live Keyring segments hold, how a record changes them, and the key
//! table their union is.

use std::collections::BTreeSet;

use super::*;
use crate::container_id::ContainerId;
use crate::error::Error;
use crate::key_table::KeyTable;
use crate::keyring_segment_change::KeyringSegmentChange;
use crate::keyring_selection::KeyringSelection;
use crate::testing::{container_id, generation, keyring_element};

/// The adoption tuple of the segment at `number`.
fn segment(number: u64) -> KeyringCommitment {
    KeyringCommitment::new(generation(number), 3, &format!("{number:02x}").repeat(32))
        .expect("a fixture holds a literal commitment")
}

fn live(numbers: &[u64]) -> LiveKeyringSegments {
    LiveKeyringSegments::new(numbers.iter().copied().map(segment).collect())
        .expect("the fixture lists its segments in generation order")
}

fn change(added: &[u64], removed: &[u64]) -> KeyringSelection {
    KeyringSelection::Segments(
        KeyringSegmentChange::new(
            added.iter().copied().map(segment).collect(),
            removed.iter().copied().map(generation).collect(),
        )
        .expect("the fixture lists both in generation order"),
    )
}

fn table(seeds: &[u8]) -> KeyTable {
    KeyTable::canonical(seeds.iter().copied().map(keyring_element).collect())
        .expect("the fixture names each Container once")
}

fn current(seeds: &[u8]) -> BTreeSet<ContainerId> {
    seeds.iter().copied().map(container_id).collect()
}

// FM-15, KL-20: a record of the segment form removes the segments it names and adds
// the ones it names, and the live segments after it are what is left.
#[test]
fn a_record_adds_and_removes_segments() {
    let after = live(&[2, 5])
        .after(&change(&[7, 8], &[2]))
        .expect("the record removes a live segment and adds newer ones");
    assert_eq!(after, live(&[5, 7, 8]));
}

// FM-15, KL-20: a record of the whole-Keyring form names the one Keyring
// generation that holds the whole key table, so the live segments after it are
// that one — the same value a segment-form record leaves where the two mean the
// same.
#[test]
fn a_whole_keyring_tuple_reads_as_one_live_segment() {
    let whole = KeyringSelection::Whole(segment(4));
    assert_eq!(
        live(&[1, 2]).after(&whole).expect("a whole tuple replaces"),
        LiveKeyringSegments::single(segment(4)),
    );
    assert_eq!(
        LiveKeyringSegments::default()
            .after(&change(&[4], &[]))
            .expect("a first segment is added to none"),
        LiveKeyringSegments::default()
            .after(&whole)
            .expect("a whole tuple replaces"),
    );
}

// FM-15: a record removes only what is live.
#[test]
fn a_record_removing_a_segment_that_is_not_live_is_refused() {
    let result = live(&[2, 5]).after(&change(&[], &[3]));
    assert!(
        matches!(result, Err(Error::KeyringSegmentNotLive { generation }) if generation.get() == 3),
        "{result:?}"
    );
}

// FM-13, FM-15: a Keyring generation is a counter, so a segment a record adds
// is newer than every segment live before it.
#[test]
fn a_record_adding_a_segment_no_newer_than_the_live_ones_is_refused() {
    let result = live(&[2, 5]).after(&change(&[5], &[5]));
    assert!(
        matches!(
            result,
            Err(Error::KeyringSegmentNotNewer { generation, newest })
                if generation.get() == 5 && newest.get() == 5
        ),
        "{result:?}"
    );
}

// FM-16: the live segments are in generation order and name each generation
// once.
#[test]
fn live_segments_out_of_generation_order_are_refused() {
    assert!(matches!(
        LiveKeyringSegments::new(vec![segment(5), segment(2)]),
        Err(Error::CollectionOutOfCanonicalOrder {
            collection: "keyring_segments",
            index: 1
        })
    ));
}

// KL-20: the key table is the union of the live segments, each current
// Container mapped exactly once.
#[test]
fn the_key_table_is_the_union_of_the_live_segments() {
    let key_table = live(&[2, 5])
        .key_table(&[table(&[1, 3]), table(&[2])], &current(&[1, 2, 3]))
        .expect("every current Container is mapped once");
    assert_eq!(key_table, table(&[1, 2, 3]));
}

// KL-20: a current Container mapped by two live segments has two
// answers to which key opens it, so the set is refused.
#[test]
fn a_current_container_in_two_live_segments_is_refused() {
    let result = live(&[2, 5]).key_table(&[table(&[1, 3]), table(&[3])], &current(&[1, 3]));
    assert!(
        matches!(
            result,
            Err(Error::ContainerInTwoKeyringSegments { container_id: id, generation })
                if id == container_id(3) && generation.get() == 5
        ),
        "{result:?}"
    );
}

// KL-20: an element of a Container that is no longer current may remain
// in a segment, and is ignored — even where another segment maps the same
// Container, since neither element is an answer about a current Container.
#[test]
fn an_element_of_a_container_that_is_not_current_is_ignored() {
    let key_table = live(&[2, 5])
        .key_table(&[table(&[1, 9]), table(&[2, 9])], &current(&[1, 2]))
        .expect("the elements of Container 9 are ignored");
    assert_eq!(key_table, table(&[1, 2]));
}

// KL-7, KL-20: the live segments cover every current Container.
#[test]
fn a_current_container_no_live_segment_maps_is_refused() {
    let result = live(&[2]).key_table(&[table(&[1])], &current(&[1, 4]));
    assert!(
        matches!(
            result,
            Err(Error::CurrentContainerInNoKeyringSegment { container_id: id })
                if id == container_id(4)
        ),
        "{result:?}"
    );
}

#[test]
fn one_key_table_is_handed_over_per_live_segment() {
    let result = live(&[2, 5]).key_table(&[table(&[1])], &current(&[1]));
    assert!(
        matches!(
            result,
            Err(Error::KeyringSegmentTablesDoNotMatch {
                segments: 2,
                tables: 1
            })
        ),
        "{result:?}"
    );
}
