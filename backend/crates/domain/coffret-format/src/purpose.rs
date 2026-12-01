use std::fmt;

use coffret_model::ControlObjectKind;

/// What a key derived from the Master Key is allowed to encrypt.
///
/// The Master Key is never an AEAD key itself: every use passes through HKDF
/// with the purpose's info string, so a key derived for one purpose is useless
/// for another and adding a purpose is adding an info string. The strings
/// spelled here are format constants — changing one would orphan every object
/// already written under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Purpose {
    /// Container Keys, wrapped into Key Envelopes.
    ContainerWrap,
    /// Journal record payloads.
    ControlJournal,
    /// Keyring replica payloads.
    ControlKeyring,
    /// Ordinary Index Snapshot payloads.
    ControlIndexSnapshot,
    /// Activation Index Snapshot payloads.
    ///
    /// Separate from [`Purpose::ControlIndexSnapshot`] so that an ordinary
    /// checkpoint presented as an epoch activation — or the reverse — fails on
    /// the key, not only on the admission table its name is checked against
    /// (spec: FM-12).
    ControlActivationSnapshot,
    /// Payloads of the pieces an Index Snapshot's manifest lists
    /// (spec: FM-11, FM-16).
    ///
    /// Separate from [`Purpose::ControlIndexSnapshot`] so that a piece
    /// presented as a checkpoint — or the reverse — fails on the key as well as
    /// on the admission table (spec: FM-12).
    ControlIndexSnapshotPiece,
    /// The key of the digest a piece's name carries (spec: FM-12, FM-16).
    ///
    /// The one purpose whose key encrypts nothing: it keys a BLAKE3 hash. A
    /// digest of a piece's plaintext under no key would let the Storage
    /// provider confirm a guess at what a piece holds; under this key it can
    /// confirm nothing, and a Master Key rotation, which draws a new Master
    /// Key, gives every piece of the new epoch a new name.
    IndexSnapshotPieceName,
    /// Retired: a Library's previous per-Library OAuth token cache on this
    /// device (spec: KD-4, KD-10), which no device opens any longer. The
    /// purpose stays so that its info string is never given to another; the
    /// manual Drive tools still seal their own cache under it.
    ///
    /// One of the two purposes whose key protects device-local state rather
    /// than a Storage Object: the cache never reaches Storage, and has no
    /// control-object kind to be reached through.
    TokenCache,
    /// An account's account-cache key, wrapped into this Library's
    /// account-cache key envelope on this device (spec: KD-12).
    ///
    /// The other purpose whose key protects device-local state: the envelope
    /// is never uploaded, and it is encrypted because the key it wraps opens a
    /// refresh token that is a bearer credential for every object this
    /// application created in that account (spec: SA-7).
    AccountCacheWrap,
}

impl Purpose {
    /// The info string this purpose is derived under.
    pub const fn info(self) -> &'static str {
        match self {
            Self::ContainerWrap => "coffret/v1/container-wrap",
            Self::ControlJournal => "coffret/v1/control/journal",
            Self::ControlKeyring => "coffret/v1/control/keyring",
            Self::ControlIndexSnapshot => "coffret/v1/control/index-snapshot",
            Self::ControlActivationSnapshot => "coffret/v1/control/activation-snapshot",
            Self::ControlIndexSnapshotPiece => "coffret/v1/control/index-snapshot-piece",
            Self::IndexSnapshotPieceName => "coffret/v1/index-snapshot-piece-name",
            Self::TokenCache => "coffret/v1/token-cache",
            Self::AccountCacheWrap => "coffret/v1/account-cache-wrap",
        }
    }

    /// The purpose that encrypts payloads of the given control-object kind.
    ///
    /// Exhaustive over [`ControlObjectKind`] and nothing else: a purpose that
    /// encrypts no control object — [`Purpose::TokenCache`],
    /// [`Purpose::AccountCacheWrap`], [`Purpose::IndexSnapshotPieceName`] — is
    /// reached by naming it, not through a kind invented to stand for it.
    pub const fn of_control_object(kind: ControlObjectKind) -> Self {
        match kind {
            ControlObjectKind::Journal => Self::ControlJournal,
            ControlObjectKind::Keyring => Self::ControlKeyring,
            ControlObjectKind::IndexSnapshot => Self::ControlIndexSnapshot,
            ControlObjectKind::ActivationSnapshot => Self::ControlActivationSnapshot,
            ControlObjectKind::IndexSnapshotPiece => Self::ControlIndexSnapshotPiece,
        }
    }
}

impl fmt::Display for Purpose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.info())
    }
}

/// Every purpose the v1 registry lists, for tests that must cover them all.
#[cfg(test)]
pub(crate) const ALL: [Purpose; 9] = [
    Purpose::ContainerWrap,
    Purpose::ControlJournal,
    Purpose::ControlKeyring,
    Purpose::ControlIndexSnapshot,
    Purpose::ControlActivationSnapshot,
    Purpose::ControlIndexSnapshotPiece,
    Purpose::IndexSnapshotPieceName,
    Purpose::TokenCache,
    Purpose::AccountCacheWrap,
];

#[cfg(test)]
mod tests {
    use super::*;

    // KD-4: the v1 purpose registry and the info string each purpose derives
    // under.
    #[test]
    fn info_strings_match_the_registry() {
        assert_eq!(Purpose::ContainerWrap.info(), "coffret/v1/container-wrap");
        assert_eq!(Purpose::ControlJournal.info(), "coffret/v1/control/journal");
        assert_eq!(Purpose::ControlKeyring.info(), "coffret/v1/control/keyring");
        assert_eq!(
            Purpose::ControlIndexSnapshot.info(),
            "coffret/v1/control/index-snapshot"
        );
        assert_eq!(
            Purpose::ControlActivationSnapshot.info(),
            "coffret/v1/control/activation-snapshot"
        );
        assert_eq!(
            Purpose::ControlIndexSnapshotPiece.info(),
            "coffret/v1/control/index-snapshot-piece"
        );
        assert_eq!(
            Purpose::IndexSnapshotPieceName.info(),
            "coffret/v1/index-snapshot-piece-name"
        );
        assert_eq!(Purpose::TokenCache.info(), "coffret/v1/token-cache");
        assert_eq!(
            Purpose::AccountCacheWrap.info(),
            "coffret/v1/account-cache-wrap"
        );
    }

    // KD-4: a key derived for one purpose is used for no other, so no two
    // purposes may share an info string.
    #[test]
    fn every_purpose_has_its_own_info_string() {
        for (i, left) in ALL.iter().enumerate() {
            for right in &ALL[i + 1..] {
                assert_ne!(left.info(), right.info());
            }
        }
    }

    // CP-12, KD-4, FM-11: each control-object kind is encrypted under its own
    // purpose.
    #[test]
    fn each_control_object_kind_maps_to_its_own_purpose() {
        assert_eq!(
            Purpose::of_control_object(ControlObjectKind::Journal),
            Purpose::ControlJournal
        );
        assert_eq!(
            Purpose::of_control_object(ControlObjectKind::Keyring),
            Purpose::ControlKeyring
        );
        assert_eq!(
            Purpose::of_control_object(ControlObjectKind::IndexSnapshot),
            Purpose::ControlIndexSnapshot
        );
        assert_eq!(
            Purpose::of_control_object(ControlObjectKind::ActivationSnapshot),
            Purpose::ControlActivationSnapshot
        );
        assert_eq!(
            Purpose::of_control_object(ControlObjectKind::IndexSnapshotPiece),
            Purpose::ControlIndexSnapshotPiece
        );
    }
}
