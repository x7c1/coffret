use crate::provider_hash::ProviderHash;

/// What this device knows of one Keyring replica it read and verified: the
/// digest Storage reported for it in the listing it was read through, and how
/// many elements its key table holds (spec: KL-1, KL-11).
///
/// Device state, never uploaded and never part of an Index Snapshot. The
/// digest is the provider's own token (see [`ProviderHash`]): good for asking
/// whether the bytes under a name are still the bytes this device read there,
/// and for nothing else. A replica whose listed digest is the one recorded here
/// is one this device has already shown valid, so the check before a commit
/// does not read it again; one whose digest changed, or that a provider lists
/// with none, is read (spec: KL-11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedReplica {
    /// The digest the listing reported for the replica when it was read.
    pub provider_hash: ProviderHash,
    /// How many elements the replica's key table holds (spec: FM-17).
    pub elements: u64,
}
