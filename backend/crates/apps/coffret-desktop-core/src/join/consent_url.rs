use zeroize::Zeroizing;

/// The URL of the consent page a join waits on, for the shell to open in the
/// system browser and for nothing else.
///
/// It carries the state that ties the provider's answer to this join, so it
/// has no `Debug` and no `Display`, and it is wiped once the wait is over: no
/// event names it, the one that tells the shell of it included (spec: EL-1,
/// LA-51).
#[derive(Clone)]
pub struct ConsentUrl(Zeroizing<String>);

impl ConsentUrl {
    pub(crate) fn new(url: &str) -> Self {
        Self(Zeroizing::new(url.to_owned()))
    }

    /// The URL, for the shell to open.
    pub fn expose(&self) -> &str {
        &self.0
    }
}
