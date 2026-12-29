use serde::{Deserialize, Deserializer};
use zeroize::Zeroizing;

/// The OAuth client's secret as a Passphrase window hands it over.
///
/// Configuration rather than key material: the Library's settings keep it and
/// every token refresh reads it, so it is not on the secret-bearing inventory
/// (spec: DK-7). It is still nobody's to read off a screen or a log, so this
/// type has no `Debug`, and what holds it until the join takes it is wiped.
pub(crate) struct EnteredClientSecret(Zeroizing<String>);

impl EnteredClientSecret {
    /// The secret for the join to authorize with, or `None` where nothing was
    /// entered. Every client the window can use has one: only a client of the
    /// type *Desktop app* may have a consent answered to a port of this device, and
    /// Google gives each of those a secret.
    pub(crate) fn into_secret(self) -> Option<String> {
        let typed = self.0.trim();
        (!typed.is_empty()).then(|| typed.to_owned())
    }
}

impl<'de> Deserialize<'de> for EnteredClientSecret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|typed| Self(Zeroizing::new(typed)))
    }
}
