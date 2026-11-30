//! What survives a trip through a Journal record of the segment form, and what
//! a reader refuses of one (spec: FM-15).

use ciborium::Value;
use coffret_model::{
    JournalRecord, KeyringCommitment, KeyringSegmentChange, KeyringSelection, LiveKeyringSegments,
};

use super::testing::{record, renamed_record, GENERATION};
use super::{decode, decode_segmented, encode_segmented};
use crate::control::testing::{array, body_keys, body_map, field, with_body_map};
use crate::error::Error;
use crate::field_numbers;
use crate::generations::generation;

fn segment(number: u64) -> KeyringCommitment {
    KeyringCommitment::new(generation(number), 3, &format!("{number:02x}"))
        .expect("a fixture holds a tuple")
}

/// The change a commit that replaced the segments at generations 2 and 3 and
/// added the Containers of its batch makes: two segments added, two removed.
fn change() -> KeyringSegmentChange {
    KeyringSegmentChange::new(
        vec![segment(5), segment(6)],
        vec![generation(2), generation(3)],
    )
    .expect("a fixture lists both in generation order")
}

fn segmented(record: JournalRecord<KeyringCommitment>) -> JournalRecord<KeyringSegmentChange> {
    record.map_keyring(|_| change())
}

// FM-15: a record of the segment form comes back as it went in, the segments
// it added and the ones it removed in one commit among the rest.
#[test]
fn a_record_adding_and_removing_segments_round_trips() {
    for record in [record(), renamed_record()] {
        let record = segmented(record);
        let payload = encode_segmented(&record).expect("encoding succeeds");
        let decoded =
            decode_segmented(&payload, generation(GENERATION)).expect("the payload reads back");
        assert_eq!(
            decoded,
            record.clone().map_keyring(KeyringSelection::Segments)
        );
    }
}

// FM-15: the segment form carries `keyring_added` and `keyring_removed` in
// place of the one Keyring tuple, the removed segments by generation alone, and
// names schema 6 in both `schema` and `required_schema`.
#[test]
fn a_segmented_record_carries_its_segments_in_place_of_one_tuple() {
    let payload = encode_segmented(&segmented(record())).expect("encoding succeeds");
    let keys = body_keys(&payload, &field_numbers::JOURNAL_RECORD);
    for absent in [
        "keyring_generation",
        "keyring_replica_count",
        "keyring_set_digest",
    ] {
        assert!(!keys.contains(&absent.to_owned()), "{absent} was written");
    }
    let mut fields = body_map(&payload, &field_numbers::JOURNAL_RECORD);
    assert_eq!(*field(&mut fields, "schema"), Value::from(6u64));
    assert_eq!(*field(&mut fields, "required_schema"), Value::from(6u64));
    assert_eq!(
        *array(&mut fields, "keyring_removed"),
        vec![Value::from(2u64), Value::from(3u64)]
    );
    assert_eq!(array(&mut fields, "keyring_added").len(), 2);
}

// FM-15: a commit that adds no Container and replaces no segment adds and
// removes none, and both lists are written empty rather than left out.
#[test]
fn a_record_changing_no_segment_writes_both_lists_empty() {
    let record = record().map_keyring(|_| KeyringSegmentChange::default());
    let payload = encode_segmented(&record).expect("encoding succeeds");
    let mut fields = body_map(&payload, &field_numbers::JOURNAL_RECORD);
    assert!(array(&mut fields, "keyring_added").is_empty());
    assert!(array(&mut fields, "keyring_removed").is_empty());
    let decoded =
        decode_segmented(&payload, generation(GENERATION)).expect("the payload reads back");
    let live = LiveKeyringSegments::single(segment(1));
    assert_eq!(
        live.after(decoded.keyring()).expect("nothing changes"),
        live
    );
}

// FM-9, FM-15: the segments are must-understand, so a reader of the whole-Keyring form
// stops at a record of the segment form as needing a newer build rather than
// reading it without its Keyring.
#[test]
fn a_reader_of_the_whole_keyring_form_stops_at_a_segmented_record() {
    let payload = encode_segmented(&segmented(record())).expect("encoding succeeds");
    let result = decode(&payload, generation(GENERATION));
    assert!(
        matches!(
            result,
            Err(Error::JournalRecordNeedsNewerBuild {
                required: 6,
                implemented: 5,
                ..
            })
        ),
        "{result:?}"
    );
}

// FM-9, FM-15: a record of the segment form naming less than 6 as its
// required schema says a reader that does not know segments may apply it,
// which is no record a writer produces.
#[test]
fn a_segmented_record_naming_a_lower_required_schema_is_malformed() {
    let payload = encode_segmented(&segmented(record())).expect("encoding succeeds");
    let mut fields = body_map(&payload, &field_numbers::JOURNAL_RECORD);
    *field(&mut fields, "required_schema") = Value::from(4u64);
    let lowered = with_body_map(
        payload.master_key_epoch,
        fields,
        &field_numbers::JOURNAL_RECORD,
    );
    let result = decode_segmented(&lowered, generation(GENERATION));
    assert!(
        matches!(result, Err(Error::MalformedJournalRecord { .. })),
        "{result:?}"
    );
}

// FM-15: both segment lists are in generation order, and a reader verifies
// that rather than sorting them.
#[test]
fn segment_lists_out_of_generation_order_are_refused() {
    let payload = encode_segmented(&segmented(record())).expect("encoding succeeds");
    for list in ["keyring_added", "keyring_removed"] {
        let mut fields = body_map(&payload, &field_numbers::JOURNAL_RECORD);
        array(&mut fields, list).reverse();
        let reordered = with_body_map(
            payload.master_key_epoch,
            fields,
            &field_numbers::JOURNAL_RECORD,
        );
        let result = decode_segmented(&reordered, generation(GENERATION));
        assert!(
            matches!(
                result,
                Err(Error::ControlPayloadOutOfOrder { array, index: 1 }) if array == list
            ),
            "{list}: {result:?}"
        );
    }
}
