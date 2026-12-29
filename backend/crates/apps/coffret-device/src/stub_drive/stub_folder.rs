use coffret_model::ControlObjectName;

use crate::device_settings::{DeviceSettings, ProviderSettings};

/// One folder of a [`StubDrive`](super::StubDrive), whose objects are the ones
/// the loopback bucket holds under a prefix.
#[derive(Clone)]
pub struct StubFolder {
    /// The id Drive minted for the folder.
    id: String,
    /// The folder's name, which says which Library it holds (spec: FM-18).
    name: String,
    /// The bucket and the prefix its objects are kept under there.
    under: String,
    /// What Drive refuses to hand over of what is in it.
    withheld: Withheld,
    /// Whether its Keyring is all it holds.
    keyring_alone: bool,
    /// Whether it is in the trash.
    trashed: bool,
}

impl StubFolder {
    /// The folder `id` holding the Library `settings` say is in the loopback
    /// bucket.
    ///
    /// # Panics
    ///
    /// If `settings` are not an S3 Library's.
    pub fn holding(id: &str, settings: &DeviceSettings) -> Self {
        let ProviderSettings::S3 { bucket, prefix, .. } = &settings.provider else {
            panic!("a stub Drive holds what the loopback bucket does");
        };
        let name = prefix
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            under: format!("{bucket}/{prefix}"),
            withheld: Withheld::Nothing,
            keyring_alone: false,
            trashed: false,
        }
    }

    /// The folder `id`, called `name`, with nothing in it.
    pub fn empty(id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            // No bucket is called this, so nothing is ever found under it.
            under: format!("an empty Drive folder/{id}/"),
            withheld: Withheld::Nothing,
            keyring_alone: false,
            trashed: false,
        }
    }

    /// The same folder, which is listed and whose objects Drive refuses to hand
    /// over.
    pub fn withheld(self) -> Self {
        Self {
            withheld: Withheld::All,
            ..self
        }
    }

    /// The same folder, whose Keyring Drive hands over and nothing else.
    pub fn withheld_past_the_keyring(self) -> Self {
        Self {
            withheld: Withheld::AllButTheKeyring,
            ..self
        }
    }

    /// The same folder before anything was committed into it: its Keyring is
    /// there, and no head nor anything else is.
    pub fn with_the_keyring_alone(self) -> Self {
        Self {
            keyring_alone: true,
            ..self
        }
    }

    /// The same folder, in the trash: listed only where a listing does not
    /// leave the trash out.
    pub fn in_the_trash(self) -> Self {
        Self {
            trashed: true,
            ..self
        }
    }

    /// Whether Drive refuses to hand over the object called `name`.
    pub(super) fn withholds(&self, name: &str) -> bool {
        match self.withheld {
            Withheld::Nothing => false,
            Withheld::AllButTheKeyring => !of_the_keyring(name),
            Withheld::All => true,
        }
    }

    /// Whether the folder has the object called `name`, where the bucket does.
    pub(super) fn has(&self, name: &str) -> bool {
        !self.keyring_alone || of_the_keyring(name)
    }

    pub(super) fn is_trashed(&self) -> bool {
        self.trashed
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn under(&self) -> &str {
        &self.under
    }
}

/// What Drive refuses to hand over of a folder's objects.
#[derive(Clone, Copy)]
enum Withheld {
    Nothing,
    AllButTheKeyring,
    All,
}

fn of_the_keyring(name: &str) -> bool {
    name.starts_with(ControlObjectName::KEYRING_REPLICA_NAME_PREFIX)
}
