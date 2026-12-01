/// How many elements a Keyring segment a commit writes holds at most.
///
/// A segment is written and read back whole, so its size bounds what one
/// commit's Keyring upload costs whatever the Library holds. At about a hundred
/// bytes an element, this cap keeps a segment well under a megabyte while a
/// Library of a million Containers stays a few hundred segments (spec: FM-17).
const DEFAULT_ELEMENT_CAP: usize = 4_096;

/// How many small segments may be live before a commit starts merging them.
///
/// Each live segment costs every check before a commit a listing of its
/// replicas and every reader of the whole key table a read, so the small ones a
/// run of small commits leaves are folded together once there are more than
/// this many, as many at a time as one commit may carry over (spec: FM-17).
const DEFAULT_SMALL_SEGMENT_LIMIT: usize = 16;

/// How a commit cuts and keeps the live Keyring segments (spec: FM-17,
/// KL-20): a writer's parameters, which no reader needs.
///
/// A segment is **small** when it holds fewer than half of `element_cap`
/// elements, and **mostly stale** when more than half of its elements are of
/// Containers that are no longer current. A commit whose batch adds
/// Containers merges the small segments, smallest first, once more than
/// `small_segment_limit` are live, and rebuilds a mostly stale segment out of
/// its current elements, carrying either in the record that adds its own
/// segment; a commit that adds none does neither (spec: FM-15). What one commit
/// carries over from the segments it rebuilds and merges together is at most
/// `element_cap` current elements, and what does not fit is left live for a
/// later commit (spec: FM-17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentPolicy {
    /// The most elements a segment holds, and the most current elements one
    /// commit carries over from the segments it rebuilds and merges
    /// (spec: FM-17).
    ///
    /// At least one: a segment that may hold nothing never holds an addition.
    pub element_cap: usize,
    /// How many small segments may be live before a commit starts merging
    /// them.
    pub small_segment_limit: usize,
    /// Whether a mostly stale segment is rebuilt out of its current elements.
    ///
    /// The elements of Containers no longer current cost every read of the
    /// segment and say nothing, and a segment is never rewritten in place to
    /// drop them (spec: KL-20).
    pub rebuild_stale: bool,
}

impl Default for SegmentPolicy {
    fn default() -> Self {
        Self {
            element_cap: DEFAULT_ELEMENT_CAP,
            small_segment_limit: DEFAULT_SMALL_SEGMENT_LIMIT,
            rebuild_stale: true,
        }
    }
}

impl SegmentPolicy {
    /// Whether a segment of `elements` elements is small.
    pub(crate) fn is_small(&self, elements: u64) -> bool {
        elements.saturating_mul(2) < self.element_cap as u64
    }

    /// Whether a segment of `elements` elements, `current` of them of current
    /// Containers, is mostly stale.
    pub(crate) fn is_stale(&self, elements: u64, current: u64) -> bool {
        self.rebuild_stale && current.saturating_mul(2) < elements
    }

    /// The cap, never below one element.
    pub(crate) fn cap(&self) -> usize {
        self.element_cap.max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::SegmentPolicy;

    // FM-17: the initial parameters the format names.
    #[test]
    fn the_initial_segment_policy_is_the_one_the_format_names() {
        let policy = SegmentPolicy::default();
        assert_eq!(policy.element_cap, 4_096);
        assert_eq!(policy.small_segment_limit, 16);
        assert!(policy.rebuild_stale);
        assert!(policy.is_small(2_047));
        assert!(!policy.is_small(2_048));
        assert!(policy.is_stale(10, 4));
        assert!(!policy.is_stale(10, 5));
    }
}
