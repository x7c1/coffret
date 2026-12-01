/// What an object is to the Library, by its name (the format's object names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    /// A Container: 32 hex characters and `.cfrt`.
    Container,
    /// A link in the control-head chain, `head-<generation>.cfrt`: a Journal
    /// record, or the activation Index Snapshot a Master Key epoch begins
    /// with (spec: FM-12).
    Record,
    /// An ordinary checkpoint, `idx-<generation>.cfrt`: an Index Snapshot,
    /// whole or a manifest.
    Checkpoint,
    /// One piece of an Index Snapshot, `piece-<generation>-<digest>.cfrt`.
    Piece,
    /// One Keyring replica, `key-<generation>-<set_digest>-r<position>-of-<count>.cfrt`.
    Keyring,
    /// Anything under the trash segment: what a removal moved there.
    Trash,
    /// Anything else.
    Other,
}

impl Role {
    /// The role of the object under `key`.
    pub fn of(key: &str) -> Self {
        let mut segments: Vec<&str> = key.split('/').collect();
        let name = segments.pop().unwrap_or_default();
        if segments.contains(&"trash") {
            return Self::Trash;
        }
        let Some(stem) = name.strip_suffix(".cfrt") else {
            return Self::Other;
        };
        if stem.starts_with("head-") {
            Self::Record
        } else if stem.starts_with("idx-") {
            Self::Checkpoint
        } else if stem.starts_with("piece-") {
            Self::Piece
        } else if stem.starts_with("key-") {
            Self::Keyring
        } else if stem.len() == 32 && stem.bytes().all(|b| b.is_ascii_hexdigit()) {
            Self::Container
        } else {
            Self::Other
        }
    }

    /// How the report names it.
    pub fn described(self) -> &'static str {
        match self {
            Self::Container => "Containers",
            Self::Record => "Journal records",
            Self::Checkpoint => "checkpoint manifests",
            Self::Piece => "Snapshot pieces",
            Self::Keyring => "Keyring replicas",
            Self::Trash => "moved to the trash (copies made by Storage)",
            Self::Other => "other objects",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_roles_apart_by_name() {
        assert_eq!(Role::of("p/head-12.cfrt"), Role::Record);
        assert_eq!(Role::of("p/idx-12.cfrt"), Role::Checkpoint);
        assert_eq!(
            Role::of(&format!("p/piece-3-{}.cfrt", "a".repeat(64))),
            Role::Piece
        );
        assert_eq!(Role::of("p/key-12-ab12-r1-of-3.cfrt"), Role::Keyring);
        assert_eq!(
            Role::of("p/0123456789abcdef0123456789abcdef.cfrt"),
            Role::Container
        );
        assert_eq!(Role::of("p/trash/head-11.cfrt"), Role::Trash);
        assert_eq!(Role::of("p/notes.txt"), Role::Other);
    }
}
