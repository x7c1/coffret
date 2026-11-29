use crate::canonical_order::{require_strictly_increasing, KEYRING_ADDED, KEYRING_REMOVED};
use crate::error::Result;
use crate::generation::Generation;
use crate::keyring_commitment::KeyringCommitment;

/// What one commit did to the live Keyring segments: the segments it added and
/// the ones it removed (spec: FM-15).
///
/// A commit that adds Containers adds a segment holding their elements. One
/// that turns a Container's envelope into a key-lost marker, or replaces a
/// segment that lost every replica, adds the segment that replaces it and
/// removes the one replaced, in the same record. A removed segment is named by
/// its generation alone: a generation names one live segment (spec: KL-10),
/// and the full tuple is already in the live list it is removed from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyringSegmentChange {
    added: Vec<KeyringCommitment>,
    removed: Vec<Generation>,
}

impl KeyringSegmentChange {
    /// The change that adds `added` and removes `removed`, or a refusal where
    /// either is not in generation order or names one generation twice.
    ///
    /// # Errors
    ///
    /// [`Error::CollectionOutOfCanonicalOrder`](crate::Error::CollectionOutOfCanonicalOrder) where either list is not
    /// strictly increasing by generation.
    pub fn new(added: Vec<KeyringCommitment>, removed: Vec<Generation>) -> Result<Self> {
        require_strictly_increasing(KEYRING_ADDED, &added, |left, right| {
            left.generation().cmp(&right.generation())
        })?;
        require_strictly_increasing(KEYRING_REMOVED, &removed, Ord::cmp)?;
        Ok(Self { added, removed })
    }

    /// The segments the commit added, in generation order.
    pub fn added(&self) -> &[KeyringCommitment] {
        &self.added
    }

    /// The generations of the segments the commit removed, in order.
    pub fn removed(&self) -> &[Generation] {
        &self.removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::testing::generation;

    /// The adoption tuple of the segment at `number`.
    fn segment(number: u64) -> KeyringCommitment {
        KeyringCommitment::new(generation(number), 3, &format!("{number:02x}").repeat(32))
            .expect("a fixture holds a literal commitment")
    }

    // FM-15: the lists a record adds and removes are in generation order and name
    // each generation once.
    #[test]
    fn change_lists_out_of_generation_order_are_refused() {
        assert!(matches!(
            KeyringSegmentChange::new(vec![segment(5), segment(5)], Vec::new()),
            Err(Error::CollectionOutOfCanonicalOrder {
                collection: "keyring_added",
                index: 1
            })
        ));
        assert!(matches!(
            KeyringSegmentChange::new(Vec::new(), vec![generation(3), generation(1)]),
            Err(Error::CollectionOutOfCanonicalOrder {
                collection: "keyring_removed",
                index: 1
            })
        ));
    }
}
