use coffret_model::{ContainerKeyStatus, Generation, IndexCheckpoint, MasterKeyEpoch};

/// What this device keeps of one current Container's key: the Key Envelope the
/// committed Keyring maps it to, or the key-lost marker it records instead,
/// with the Keyring generation and the Master Key epoch it was taken from
/// (spec: KL-7, KL-19).
///
/// Device state, never uploaded and never part of an Index Snapshot. It is a
/// copy of what one committed replica carries, and the replicas on Storage stay
/// what a restore and a repair rely on (spec: KL-6, KL-11, KL-13): losing every
/// row of it makes a fetch read the Keyring, and leaves this device unable
/// to replace a live segment that lost every replica, whose current elements
/// only these rows still name (spec: KL-16, KL-19). The envelope is sealed
/// under a key derived from the Master Key (spec: FM-14), so keeping it on the
/// device keeps no key material in the clear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptEnvelope {
    /// The envelope, or the key-lost marker (spec: KL-7, KL-17).
    pub key: ContainerKeyStatus,
    /// The committed Keyring generation it was taken from.
    pub generation: Generation,
    /// The Master Key epoch that generation belongs to (spec: KL-10).
    pub master_key_epoch: MasterKeyEpoch,
}

impl KeptEnvelope {
    /// Whether it was taken from one of the live Keyring segments `checkpoint`
    /// names, under its epoch: the segments a fetch may open a Container under
    /// (spec: KL-3, KL-19, KL-20).
    ///
    /// A row taken from a segment no longer live is not used: a commit that
    /// records a Container's key as lost replaces the segment holding it, and a
    /// fetch answers what the live segments say (spec: KL-7, RV-8).
    pub fn taken_at(&self, checkpoint: &IndexCheckpoint) -> bool {
        self.master_key_epoch == checkpoint.master_key_epoch()
            && checkpoint
                .keyring()
                .segments()
                .iter()
                .any(|segment| segment.generation() == self.generation)
    }
}
