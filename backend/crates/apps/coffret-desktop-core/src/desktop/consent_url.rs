use super::Desktop;
use crate::ConsentUrl;

impl Desktop {
    /// The consent page a join waits on, for the shell to open in the system
    /// browser; `None` while no join waits for a consent (spec: LA-51).
    pub fn consent_url(&self) -> Option<ConsentUrl> {
        self.shared.joins.consent()
    }
}
