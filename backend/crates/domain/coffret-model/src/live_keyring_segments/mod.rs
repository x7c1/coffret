//! The Keyring as live segments: which Keyring generations together hold the
//! key table, and how a Journal record changes that set (spec: FM-15, FM-16,
//! FM-17).
//!
//! A **segment** is a Keyring generation like any other — the same object
//! name, the same payload (spec: FM-12, FM-17) — that holds the elements of the
//! Containers one commit added rather than of every current Container. The
//! Library's key table is the union of the **live** segments, and the live
//! segments together map every current Container exactly once (spec: KL-7,
//! KL-20).
//!
//! A Keyring generation written before segments existed, holding every
//! Container of the Library at the time, is a segment like any other: it is
//! live until a record removes it (spec: FM-17).
//!
//! What a Journal record says about the Keyring is the segments its commit
//! added and the ones it removed
//! ([`KeyringSegmentChange`](crate::KeyringSegmentChange)). Applying it to the
//! live segments before it, with [`LiveKeyringSegments::after`], gives the live
//! segments after it.

use crate::canonical_order::{require_strictly_increasing, KEYRING_SEGMENTS};
use crate::error::Result;
use crate::generation::Generation;
use crate::keyring_commitment::KeyringCommitment;

mod after;
mod key_table;

#[cfg(test)]
mod tests;

/// The Keyring segments whose union is the Library's key table at one
/// committed state (spec: FM-16, FM-17, KL-20).
///
/// Each segment is named by its adoption tuple — generation, replica count, and
/// set digest, a [`KeyringCommitment`] (spec: KL-3); the Master Key epoch is
/// the checkpoint's or the record's (spec: CK-3).
///
/// The segments are held in generation order, strictly, because a generation
/// numbers one Keyring set for the Library's whole life (spec: FM-13, KL-10):
/// two live segments at one generation would be one name for two sets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveKeyringSegments {
    segments: Vec<KeyringCommitment>,
}

impl LiveKeyringSegments {
    /// The live segments `segments` name, or a refusal where they are not in
    /// generation order or name one generation twice.
    ///
    /// # Errors
    ///
    /// [`Error::CollectionOutOfCanonicalOrder`](crate::Error::CollectionOutOfCanonicalOrder) where `segments` is not
    /// strictly increasing by generation.
    pub fn new(segments: Vec<KeyringCommitment>) -> Result<Self> {
        require_strictly_increasing(KEYRING_SEGMENTS, &segments, |left, right| {
            left.generation().cmp(&right.generation())
        })?;
        Ok(Self { segments })
    }

    /// The live segments, in generation order.
    pub fn segments(&self) -> &[KeyringCommitment] {
        &self.segments
    }

    /// The newest live generation, and `None` where no segment is live.
    pub fn newest(&self) -> Option<Generation> {
        self.segments.last().map(KeyringCommitment::generation)
    }
}
