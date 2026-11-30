use coffret_model::{
    ContainerKeyStatus, Generation, IndexCheckpoint, KeyTable, LiveKeyringSegments, MasterKeyEpoch,
};

use super::KeptEnvelope;

/// The key tables of some of the live Keyring segments, handed to
/// [`Index::keep_envelopes`](crate::Index::keep_envelopes) for the device to
/// keep (spec: KL-19, KL-20).
///
/// Some rather than all: a commit hands over the segments it added, and a
/// catch-up the ones that became live while it caught up, so neither reads
/// back what this device already keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedEnvelopes {
    /// The Master Key epoch the segments belong to (spec: KL-10).
    pub master_key_epoch: MasterKeyEpoch,
    /// The live segments the catalog stood on when the tables were read: the
    /// condition under which an Index keeps them.
    pub live: LiveKeyringSegments,
    /// The key tables, each with the generation of the live segment it is of
    /// (spec: KL-6).
    pub tables: Vec<(Generation, KeyTable)>,
}

impl CommittedEnvelopes {
    /// Whether `checkpoint` stands on these live segments: the condition under
    /// which an Index keeps their envelopes.
    pub fn named_by(&self, checkpoint: &IndexCheckpoint) -> bool {
        &self.live == checkpoint.keyring() && self.master_key_epoch == checkpoint.master_key_epoch()
    }

    /// The row this device keeps for an element of the segment at `generation`.
    pub fn kept(&self, generation: Generation, key: ContainerKeyStatus) -> KeptEnvelope {
        KeptEnvelope {
            key,
            generation,
            master_key_epoch: self.master_key_epoch,
        }
    }
}
