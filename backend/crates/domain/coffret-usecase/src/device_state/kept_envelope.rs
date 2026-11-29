use coffret_model::{
    ContainerKeyStatus, Generation, IndexCheckpoint, KeyTable, KeyringCommitment, MasterKeyEpoch,
};

/// What this device keeps of one current Container's key: the Key Envelope the
/// committed Keyring maps it to, or the key-lost marker it records instead,
/// with the Keyring generation and the Master Key epoch it was taken from
/// (spec: KL-7, KL-19).
///
/// Device state, never uploaded and never part of an Index Snapshot. It is a
/// copy of what one committed replica carries, and the replicas on Storage stay
/// what a restore and a repair rely on (spec: KL-6, KL-11, KL-13): losing every
/// row of it costs a read of the Keyring and nothing else. The envelope is
/// sealed under a key derived from the Master Key (spec: FM-14), so keeping it
/// on the device keeps no key material in the clear.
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
    /// Whether it was taken from the committed Keyring generation `checkpoint`
    /// names, which is the one generation a fetch may open a Container under
    /// (spec: KL-3, KL-19).
    ///
    /// A row taken from an earlier generation is not used, even though a
    /// commit carries a surviving Container's element over unchanged: a later
    /// generation may record the key as lost where the earlier one held an
    /// envelope (spec: KL-7, RV-8), and a fetch answers what the committed
    /// Keyring says.
    pub fn taken_at(&self, checkpoint: &IndexCheckpoint) -> bool {
        self.generation == checkpoint.keyring().generation()
            && self.master_key_epoch == checkpoint.master_key_epoch()
    }
}

/// One committed Keyring generation's key table, handed to
/// [`Index::keep_envelopes`](crate::Index::keep_envelopes) for the device to
/// keep (spec: KL-19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedEnvelopes {
    /// The Master Key epoch the generation belongs to (spec: KL-10).
    pub master_key_epoch: MasterKeyEpoch,
    /// The commitment that selected the generation (spec: KL-3).
    pub keyring: KeyringCommitment,
    /// What every replica of it carries (spec: KL-6).
    pub key_table: KeyTable,
}

impl CommittedEnvelopes {
    /// Whether `checkpoint` names this generation: the condition under which
    /// an Index keeps its envelopes.
    pub fn named_by(&self, checkpoint: &IndexCheckpoint) -> bool {
        &self.keyring == checkpoint.keyring()
            && self.master_key_epoch == checkpoint.master_key_epoch()
    }

    /// The row this device keeps for an element of the key table.
    pub fn kept(&self, key: ContainerKeyStatus) -> KeptEnvelope {
        KeptEnvelope {
            key,
            generation: self.keyring.generation(),
            master_key_epoch: self.master_key_epoch,
        }
    }
}
