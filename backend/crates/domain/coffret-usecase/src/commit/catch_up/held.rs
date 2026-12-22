//! What a catch-up's walk keeps of the records it passes, for the replay that
//! comes back up over them, and the bounds on that keeping (spec: CK-12).

use std::collections::BTreeMap;

use coffret_format::DecodedControlObject;
use coffret_model::Generation;

/// The most decoded control objects one catch-up keeps from its walk
/// (spec: CK-12).
///
/// The walk goes down a stretch of Journal whose length nothing on this device
/// sets: the checkpoint policy's threshold is a trigger and not a bound, and a
/// Snapshot upload another device failed to land leaves the stretch growing
/// until the next one does (spec: CK-8). So the number of records the walk
/// passes is whatever the Library has, and the number it *holds* is this.
///
/// A few hundred is past the stretch the policy aims for and well inside what
/// one process can hold of records this small, which makes it the point where
/// the saving stops being worth its memory rather than a budget the ordinary
/// case is expected to reach.
pub(in crate::commit) const MAX_HELD_RECORDS: usize = 256;

/// The most decoded payload bytes it keeps over that same walk (spec: CK-12).
///
/// The count above bounds the map; this bounds what is in it, because a record
/// is sized by the batch it committed and may be 256 MiB on its own
/// (spec: FM-11) — two hundred of those would be a bound in name only. At 64
/// MiB the whole walk costs what the format allows one Keyring replica, the
/// smallest of its control-object ceilings (spec: FM-11), so a catch-up adds
/// about one more object's worth rather than a multiple of the Library's
/// length. A single record past this on its own is simply never kept, and the
/// replay fetches it again.
const MAX_HELD_BYTES: u64 = 64 * 1024 * 1024;

/// What a catch-up's walk keeps for the replay that comes back up after it.
///
/// The pairing is the whole reason to keep anything: the walk goes down from
/// the newest head, the replay comes back up from the checkpoint, and the
/// records are the same ones — so holding one saves fetching it twice. What the
/// pairing does not come with is a bound, and both halves of the cost are set
/// elsewhere: how many records there are by the Library (spec: CK-8), how large
/// one may be by the format (spec: FM-11).
///
/// So the keeping is bounded and the walking is not: a record that would not
/// fit under either budget is passed over, and the replay reads that one from
/// Storage again — the same records, in the same order, to the same head
/// (spec: CK-12).
///
/// That sameness is what the rule obliges. The two budgets above are this
/// build's own memory choice, not numbers another implementation has to match:
/// one that held none of the walk and fetched every record twice would arrive
/// at the same head from the same starting point.
#[derive(Default)]
pub(super) struct Held {
    records: BTreeMap<Generation, DecodedControlObject>,
    bytes: u64,
    passed_over: u64,
}

impl Held {
    /// Keeps one decoded record for the replay, where there is room for it.
    pub(super) fn keep(&mut self, generation: Generation, decoded: DecodedControlObject) {
        let cost = decoded.payload.body.len() as u64;
        if self.records.len() >= MAX_HELD_RECORDS
            || self.bytes.saturating_add(cost) > MAX_HELD_BYTES
        {
            self.passed_over += 1;
            return;
        }
        self.bytes += cost;
        self.records.insert(generation, decoded);
    }

    /// Takes back the record at one generation, if the walk kept it.
    pub(super) fn take(&mut self, generation: Generation) -> Option<DecodedControlObject> {
        self.records.remove(&generation)
    }

    /// How many records the walk kept.
    pub(super) fn kept(&self) -> usize {
        self.records.len()
    }

    /// How many records the walk passed over for want of room, which the
    /// replay reads from Storage again.
    pub(super) fn passed_over(&self) -> u64 {
        self.passed_over
    }
}

#[cfg(test)]
mod tests {
    use coffret_format::ControlPayload;
    use coffret_model::{ControlObjectKind, MasterKeyEpoch, ReplicaPosition};

    use super::*;
    use crate::generations::generation;

    /// One decoded Journal record whose payload weighs `bytes`.
    ///
    /// The bytes are never read, so they are never written either: what a case
    /// here is about is the accounting, and the pages behind a zeroed vector
    /// stay unmapped until somebody touches them.
    fn record_of(bytes: usize) -> DecodedControlObject {
        DecodedControlObject {
            kind: ControlObjectKind::Journal,
            generation: Generation::FIRST,
            replica: ReplicaPosition::SINGLE,
            payload: ControlPayload::new(MasterKeyEpoch::FIRST, vec![0; bytes]),
        }
    }

    // CK-12: the count is not the whole of the bound, because one record is
    // sized by the batch that committed it and may be 256 MiB on its own
    // (spec: FM-11) — a few hundred of those would be a bound in name only. So
    // what the walk holds is bounded in bytes as well, and the record that
    // would pass the budget is left for the replay to fetch again rather than
    // half-kept.
    #[test]
    fn a_walk_stops_keeping_once_the_records_come_to_too_much() {
        let half = (MAX_HELD_BYTES / 2) as usize + 1;
        let mut held = Held::default();

        held.keep(generation(1), record_of(half));
        held.keep(generation(2), record_of(half));

        assert_eq!(
            held.records.len(),
            1,
            "two records past the budget between them cost one of them its place",
        );
        assert_eq!(held.passed_over, 1);
        assert!(
            held.take(generation(2)).is_none(),
            "and the one passed over is the one the replay reads again",
        );
    }

    // The same budget, met by one record rather than by a stretch of them: a
    // record larger than the whole of what a walk holds is never held at any
    // point in one, so a Library with an oversized record in it does not turn
    // every catch-up into an allocation the size of that record.
    #[test]
    fn a_record_larger_than_the_whole_budget_is_never_kept() {
        let mut held = Held::default();

        held.keep(generation(1), record_of(MAX_HELD_BYTES as usize + 1));

        assert!(held.records.is_empty(), "nothing was kept for it");
        assert_eq!(
            held.bytes, 0,
            "and nothing was accounted against the budget"
        );
    }

    // The count budget, at the boundary: what the walk holds is the bound, and
    // the records past it are the ones the replay reads a second time
    // (spec: CK-12).
    #[test]
    fn a_walk_longer_than_the_count_keeps_the_count_and_no_more() {
        let mut held = Held::default();

        for number in 1..=MAX_HELD_RECORDS as u64 + 4 {
            held.keep(generation(number), record_of(8));
        }

        assert_eq!(held.records.len(), MAX_HELD_RECORDS);
        assert_eq!(held.passed_over, 4);
    }
}
