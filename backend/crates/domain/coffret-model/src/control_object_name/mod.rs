use std::fmt;

use crate::container_id::ContainerId;
use crate::control_object_kind::ControlObjectKind;
use crate::error::{Error, Result};
use crate::generation::Generation;
use crate::lowercase_hex::is_nonempty_lowercase_hex;
use crate::replica_position::ReplicaPosition;

mod parse;

#[cfg(test)]
mod tests;

/// The name a control object is stored under.
///
/// Control objects carry recognizable names because recovery discovers them by
/// name before any index exists:
///
/// ```text
/// head-<generation>.cfrt                                 a link in the control-head chain
/// idx-<generation>.cfrt                                  an ordinary Index Snapshot
/// key-<generation>-<set_digest>-r<index>-of-<count>.cfrt  a Keyring replica
/// piece-<generation>-<digest>.cfrt                       one piece of an Index Snapshot
/// ```
///
/// A name says what an object is **for**, not what it **is**: the head chain,
/// an ordinary checkpoint, a Keyring replica. Which kind an object is rides in
/// its authenticated header (spec: FM-11), because one head position admits
/// two kinds — the ordinary Journal record and the Index Snapshot that
/// activates a new Master Key epoch both compete for the same successor slot,
/// so naming them differently would leave two keys where the commit protocol
/// needs one (spec: CP-2, CP-3). [`admits`](Self::admits) is the whole of that
/// relation, and parsing a name therefore yields no kind at all.
///
/// A link in the head chain, an Index Snapshot, and a piece of one are written
/// once each, so their names carry no replica position and they report
/// [`ReplicaPosition::SINGLE`].
///
/// Numbers are spelled in decimal without leading zeros, so one object has
/// exactly one name: a reader that accepted `head-007.cfrt` as generation 7
/// would let two names claim the same object.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ControlObjectName {
    /// A link in the control-head chain: a Journal record, or the Index
    /// Snapshot that activated an epoch at this generation.
    Head {
        /// Which generation of the head chain this object occupies.
        generation: Generation,
    },
    /// An ordinary Index Snapshot.
    IndexSnapshot {
        /// The generation of the head this Snapshot checkpoints (spec: CK-10).
        generation: Generation,
    },
    /// One replica of a Keyring.
    KeyringReplica {
        /// Which generation of the Keyring this replica belongs to.
        generation: Generation,
        /// The digest of the key table the replica set carries.
        ///
        /// Its contents are the Keyring's business; a name only needs it to be
        /// a lowercase hex token, so that it cannot swallow the separators the
        /// rest of the name is parsed on.
        set_digest: String,
        /// Which replica this is, out of how many.
        replica: ReplicaPosition,
    },
    /// One piece of an Index Snapshot (spec: FM-12, FM-16).
    IndexSnapshotPiece {
        /// The generation of the checkpoint that first wrote the piece
        /// (spec: FM-13).
        generation: Generation,
        /// The keyed digest of the piece's content, as 64 lowercase hex
        /// characters (spec: FM-16).
        ///
        /// One content has one digest, so one piece has one name, and a
        /// listing says which pieces exist without opening any of them.
        digest: String,
    },
}

/// The name prefix of a link in the control-head chain.
const HEAD_PREFIX: &str = "head-";
/// The name prefix of an ordinary Index Snapshot.
const INDEX_SNAPSHOT_PREFIX: &str = "idx-";
/// The name prefix of a Keyring replica.
const KEYRING_PREFIX: &str = "key-";
/// The name prefix of a piece of an Index Snapshot.
const PIECE_PREFIX: &str = "piece-";
/// How many lowercase hex characters a piece's digest is spelled in: the 32
/// bytes of a BLAKE3-256 output (spec: FM-12, FM-16).
const PIECE_DIGEST_HEX_LEN: usize = 64;

impl ControlObjectName {
    /// What the name of every link in the control-head chain starts with, and
    /// the name of no other object a Library stores does.
    ///
    /// For a caller that has to ask Storage for control objects by prefix
    /// rather than by name — whether a place still holds a head or a Snapshot,
    /// when which ones survive depends on what has been pruned (spec: CK-4,
    /// CK-6). Taken from here rather than spelled again, so the prefix asked
    /// about is the one [`head`](Self::head) names objects with. A name
    /// carrying it is not yet a head's:
    /// [`names_a_head_or_index_snapshot`](Self::names_a_head_or_index_snapshot)
    /// is what says so.
    pub const HEAD_NAME_PREFIX: &'static str = HEAD_PREFIX;

    /// What the name of every ordinary Index Snapshot starts with, and the name
    /// of no other object a Library stores does.
    ///
    /// The counterpart of [`HEAD_NAME_PREFIX`](Self::HEAD_NAME_PREFIX) for the
    /// names [`index_snapshot`](Self::index_snapshot) spells.
    pub const INDEX_SNAPSHOT_NAME_PREFIX: &'static str = INDEX_SNAPSHOT_PREFIX;

    /// What the name of every Keyring replica starts with, and the name of no
    /// other object a Library stores does.
    ///
    /// The counterpart of [`HEAD_NAME_PREFIX`](Self::HEAD_NAME_PREFIX) for the
    /// names [`keyring_replica`](Self::keyring_replica) spells.
    pub const KEYRING_REPLICA_NAME_PREFIX: &'static str = KEYRING_PREFIX;

    /// What the name of every piece of an Index Snapshot starts with, and the
    /// name of no other object a Library stores does.
    ///
    /// The counterpart of [`HEAD_NAME_PREFIX`](Self::HEAD_NAME_PREFIX) for the
    /// names [`index_snapshot_piece`](Self::index_snapshot_piece) spells. It is
    /// not among [`NAME_PREFIXES`](Self::NAME_PREFIXES): those are the roles
    /// every commit and catch-up lists, and a piece is listed only by a
    /// checkpoint about to write a manifest and by a catch-up whose walk meets
    /// one, under this prefix of its own.
    pub const INDEX_SNAPSHOT_PIECE_NAME_PREFIX: &'static str = PIECE_PREFIX;

    /// The prefix of every role a commit and a catch-up list control objects
    /// by, in the byte order of the prefixes.
    ///
    /// For a caller that wants those control objects and nothing else from a
    /// listing: one walk per prefix leaves the Containers out, whose names are
    /// 32 lowercase hex digits (spec: FM-3) and so start with none of these.
    /// Every name [`Display`](fmt::Display) spells starts with the
    /// [`name_prefix`](Self::name_prefix) of its role, and every role a commit
    /// or a catch-up reads has its prefix here. A piece of an Index Snapshot
    /// (spec: FM-16) is the one role left out, under
    /// [`INDEX_SNAPSHOT_PIECE_NAME_PREFIX`](Self::INDEX_SNAPSHOT_PIECE_NAME_PREFIX):
    /// it is read by the name a manifest gives it, so only a flow that reads
    /// or writes a manifest lists the pieces, and the others pay nothing for
    /// them.
    ///
    /// The order is the one a listing sorted by name walks them in — heads,
    /// then Snapshots, then Keyring replicas — which matters to a reader that
    /// walks them one after another while other devices commit: a commit puts
    /// its Keyring replicas before the head that names them (spec: CP-8), so a
    /// head seen in the first walk has its replicas there for the last.
    pub const NAME_PREFIXES: [&'static str; 3] =
        [HEAD_PREFIX, INDEX_SNAPSHOT_PREFIX, KEYRING_PREFIX];

    /// The name of one generation of the control-head chain.
    pub const fn head(generation: Generation) -> Self {
        Self::Head { generation }
    }

    /// Whether `name` is the name of a link in the control-head chain or of an
    /// ordinary Index Snapshot.
    ///
    /// The two roles of which a Library that has committed anything always
    /// holds at least one, whatever has been pruned — the invariant the
    /// domain rules in `docs/concepts/journal/` state, with their reasons
    /// (spec: CK-2, CK-4, CK-6).
    ///
    /// The whole name is read, so a name that merely starts with one of the two
    /// prefixes — no generation after it, a second spelling of one, another
    /// extension — is neither.
    pub fn names_a_head_or_index_snapshot(name: &str) -> bool {
        matches!(
            Self::parse(name),
            Ok(Self::Head { .. } | Self::IndexSnapshot { .. })
        )
    }

    /// The name the successor of the head at `generation` is created under.
    ///
    /// Both successor kinds derive the same name from the same head, which is
    /// what makes the conditional create that decides a commit a race between
    /// them rather than two uncontested writes (spec: CP-2, CP-3, FM-13).
    pub fn successor_of(generation: Generation) -> Result<Self> {
        Ok(Self::head(generation.next()?))
    }

    /// The name of the ordinary Index Snapshot checkpointing one head.
    pub const fn index_snapshot(generation: Generation) -> Self {
        Self::IndexSnapshot { generation }
    }

    /// The name of one replica of one generation of the Keyring.
    pub fn keyring_replica(
        generation: Generation,
        set_digest: &str,
        replica: ReplicaPosition,
    ) -> Result<Self> {
        // What is refused here is the digest, not a whole name, so the refusal
        // names the digest — and `parse` lets it travel as it stands once the
        // rest of a name has already read as a replica's, which is what keeps
        // a corrupt digest field distinguishable from a name of no known form.
        if !is_nonempty_lowercase_hex(set_digest) {
            return Err(Error::InvalidSetDigest {
                digest: set_digest.to_owned(),
            });
        }
        Ok(Self::KeyringReplica {
            generation,
            set_digest: set_digest.to_owned(),
            replica,
        })
    }

    /// The name of one piece of an Index Snapshot: the generation of the
    /// checkpoint that first wrote it, and the keyed digest of its content
    /// (spec: FM-12, FM-16).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPieceDigest`] where `digest` is not 64 lowercase hex
    /// characters.
    pub fn index_snapshot_piece(generation: Generation, digest: &str) -> Result<Self> {
        if digest.len() != PIECE_DIGEST_HEX_LEN || !is_nonempty_lowercase_hex(digest) {
            return Err(Error::InvalidPieceDigest {
                digest: digest.to_owned(),
            });
        }
        Ok(Self::IndexSnapshotPiece {
            generation,
            digest: digest.to_owned(),
        })
    }

    /// Whether an object of `kind` may be stored under this name (spec: FM-12).
    ///
    /// Every pairing outside this table is refused before decryption.
    pub const fn admits(&self, kind: ControlObjectKind) -> bool {
        matches!(
            (self, kind),
            (
                Self::Head { .. },
                ControlObjectKind::Journal | ControlObjectKind::ActivationSnapshot
            ) | (Self::IndexSnapshot { .. }, ControlObjectKind::IndexSnapshot)
                | (Self::KeyringReplica { .. }, ControlObjectKind::Keyring)
                | (
                    Self::IndexSnapshotPiece { .. },
                    ControlObjectKind::IndexSnapshotPiece
                )
        )
    }

    /// What this name starts with: one of [`NAME_PREFIXES`](Self::NAME_PREFIXES).
    pub const fn name_prefix(&self) -> &'static str {
        match self {
            Self::Head { .. } => HEAD_PREFIX,
            Self::IndexSnapshot { .. } => INDEX_SNAPSHOT_PREFIX,
            Self::KeyringReplica { .. } => KEYRING_PREFIX,
            Self::IndexSnapshotPiece { .. } => PIECE_PREFIX,
        }
    }

    /// The generation the name encodes.
    pub const fn generation(&self) -> Generation {
        match self {
            Self::Head { generation }
            | Self::IndexSnapshot { generation }
            | Self::KeyringReplica { generation, .. }
            | Self::IndexSnapshotPiece { generation, .. } => *generation,
        }
    }

    /// The replica position the name encodes.
    pub const fn replica(&self) -> ReplicaPosition {
        match self {
            Self::Head { .. } | Self::IndexSnapshot { .. } | Self::IndexSnapshotPiece { .. } => {
                ReplicaPosition::SINGLE
            }
            Self::KeyringReplica { replica, .. } => *replica,
        }
    }

    /// The digest a Keyring replica's name carries, if this is one.
    pub fn set_digest(&self) -> Option<&str> {
        match self {
            Self::KeyringReplica { set_digest, .. } => Some(set_digest),
            _ => None,
        }
    }

    /// The digest a piece's name carries, if this is one (spec: FM-12).
    pub fn piece_digest(&self) -> Option<&str> {
        match self {
            Self::IndexSnapshotPiece { digest, .. } => Some(digest),
            _ => None,
        }
    }
}

impl fmt::Display for ControlObjectName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let extension = ContainerId::STORAGE_EXTENSION;
        match self {
            Self::Head { generation } => {
                write!(f, "{HEAD_PREFIX}{generation}{extension}")
            }
            Self::IndexSnapshot { generation } => {
                write!(f, "{INDEX_SNAPSHOT_PREFIX}{generation}{extension}")
            }
            Self::KeyringReplica {
                generation,
                set_digest,
                replica,
            } => write!(
                f,
                "{KEYRING_PREFIX}{generation}-{set_digest}-r{}-of-{}{extension}",
                replica.index(),
                replica.count()
            ),
            Self::IndexSnapshotPiece { generation, digest } => {
                write!(f, "{PIECE_PREFIX}{generation}-{digest}{extension}")
            }
        }
    }
}
