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
    /// Whether Drive refuses to hand over what is in it.
    withheld: bool,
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
            withheld: false,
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
            withheld: false,
            trashed: false,
        }
    }

    /// The same folder, which is listed and whose objects Drive refuses to hand
    /// over.
    pub fn withheld(self) -> Self {
        Self {
            withheld: true,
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

    pub(super) fn is_withheld(&self) -> bool {
        self.withheld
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
