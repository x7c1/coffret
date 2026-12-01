//! What survives a trip through a Journal record's Keyring segments, and what a
//! reader refuses of them (spec: FM-15).

use ciborium::Value;
use coffret_model::{JournalRecord, KeyringCommitment, KeyringSegmentChange, LiveKeyringSegments};

use super::testing::{record, renamed_record, GENERATION};
use super::{decode, encode};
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

fn replacing(record: JournalRecord) -> JournalRecord {
    record.map_keyring(|_| change())
}

// FM-15: a record comes back as it went in, the segments it added and the ones
// it removed in one commit among the rest.
#[test]
fn a_record_adding_and_removing_segments_round_trips() {
    for record in [record(), renamed_record()] {
        let record = replacing(record);
        let payload = encode(&record).expect("encoding succeeds");
        let decoded = decode(&payload, generation(GENERATION)).expect("the payload reads back");
        assert_eq!(decoded, record);
    }
}

// FM-15: a record carries `keyring_added` and `keyring_removed` and no single
// Keyring tuple, the removed segments by generation alone, and names schema 6
// in both `schema` and `required_schema`.
#[test]
fn a_record_carries_its_segments_and_no_single_tuple() {
    let payload = encode(&replacing(record())).expect("encoding succeeds");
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
    let payload = encode(&record).expect("encoding succeeds");
    let mut fields = body_map(&payload, &field_numbers::JOURNAL_RECORD);
    assert!(array(&mut fields, "keyring_added").is_empty());
    assert!(array(&mut fields, "keyring_removed").is_empty());
    let decoded = decode(&payload, generation(GENERATION)).expect("the payload reads back");
    let live = LiveKeyringSegments::new(vec![segment(1)]).expect("one segment is in order");
    assert_eq!(
        live.after(decoded.keyring()).expect("nothing changes"),
        live
    );
}

// FM-15: a record of schema 4 or 5 names one Keyring tuple in place of the
// segments — the whole-Keyring form — which is a form this build no longer
// reads. It is refused as a schema below the lowest one read, never read as a
// record changing no segment.
#[test]
fn a_record_of_the_whole_keyring_form_is_refused() {
    let payload = encode(&record()).expect("encoding succeeds");
    for schema in [4u64, 5] {
        let mut fields = body_map(&payload, &field_numbers::JOURNAL_RECORD);
        fields
            .retain(|(key, _)| !matches!(key.as_text(), Some("keyring_added" | "keyring_removed")));
        *field(&mut fields, "schema") = Value::from(schema);
        *field(&mut fields, "required_schema") = Value::from(4u64);
        for (name, value) in [
            ("keyring_generation", Value::from(4u64)),
            ("keyring_replica_count", Value::from(3u64)),
            ("keyring_set_digest", Value::Text("beef".to_owned())),
        ] {
            fields.push((Value::Text(name.to_owned()), value));
        }
        let whole = with_body_map(
            payload.master_key_epoch,
            fields,
            &field_numbers::JOURNAL_RECORD,
        );
        let result = decode(&whole, generation(GENERATION));
        assert!(
            matches!(
                result,
                Err(Error::UnsupportedJournalRecordSchema { schema: found }) if found == schema
            ),
            "schema {schema}: {result:?}"
        );
        let said = result.expect_err("refused").to_string();
        assert!(said.contains("no longer reads"), "{said}");
    }
}

// FM-9, FM-15: a record naming less than 6 as its required schema says a
// reader that does not know segments may apply it, which is no record a writer
// produces.
#[test]
fn a_record_naming_a_lower_required_schema_is_malformed() {
    let payload = encode(&replacing(record())).expect("encoding succeeds");
    let mut fields = body_map(&payload, &field_numbers::JOURNAL_RECORD);
    *field(&mut fields, "required_schema") = Value::from(4u64);
    let lowered = with_body_map(
        payload.master_key_epoch,
        fields,
        &field_numbers::JOURNAL_RECORD,
    );
    let result = decode(&lowered, generation(GENERATION));
    assert!(
        matches!(result, Err(Error::MalformedJournalRecord { .. })),
        "{result:?}"
    );
}

// FM-15: both segment lists are in generation order, and a reader verifies
// that rather than sorting them.
#[test]
fn segment_lists_out_of_generation_order_are_refused() {
    let payload = encode(&replacing(record())).expect("encoding succeeds");
    for list in ["keyring_added", "keyring_removed"] {
        let mut fields = body_map(&payload, &field_numbers::JOURNAL_RECORD);
        array(&mut fields, list).reverse();
        let reordered = with_body_map(
            payload.master_key_epoch,
            fields,
            &field_numbers::JOURNAL_RECORD,
        );
        let result = decode(&reordered, generation(GENERATION));
        assert!(
            matches!(
                result,
                Err(Error::ControlPayloadOutOfOrder { array, index: 1 }) if array == list
            ),
            "{list}: {result:?}"
        );
    }
}
