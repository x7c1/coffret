use std::sync::{Mutex, PoisonError};

use coffret_usecase::commit::ShortKeyring;

/// What opening a Library found that no run has said yet (spec: KL-15).
///
/// Opening a Library its catalog does not name yet catches the catalog up to
/// read the name another device may have given it (spec: FM-15). That catch-up
/// reads the committed Keyring once and keeps the envelopes it read, so the
/// fetches after it open their Containers without reading the set again
/// (spec: KL-19) — and a set it found short would be said by nobody. So the
/// finding waits here for the first run over this open Library whose answer
/// carries what a read of the Keyring found, and is said there, once.
///
/// Taken rather than read, because a process that stays up runs many of them,
/// and the same finding said by each would be one thing told many times.
#[derive(Debug, Default)]
pub struct FoundOpening(Mutex<Option<ShortKeyring>>);

impl FoundOpening {
    /// What the open's catch-up found, waiting to be said.
    pub(crate) fn new(short: Option<ShortKeyring>) -> Self {
        Self(Mutex::new(short))
    }

    /// Hands what is waiting to the run that says it, leaving nothing.
    pub fn take(&self) -> Option<ShortKeyring> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// `found`, the run's own finding about the Keyring, together with what
    /// the open found, which is taken: the graver of the two, a position
    /// established as lost outranking one Storage only did not hand over
    /// (spec: KL-15).
    pub(crate) fn said_with(&self, found: Option<ShortKeyring>) -> Option<ShortKeyring> {
        match (self.take(), found) {
            (Some(opened), Some(found)) if found.established() && !opened.established() => {
                Some(found)
            }
            (opened, found) => opened.or(found),
        }
    }
}

#[cfg(test)]
mod tests {
    use coffret_model::Generation;
    use coffret_usecase::commit::ShortKeyring;

    use super::FoundOpening;

    // KL-15: what an open found is said once, by the first run that says what
    // the Keyring was found to be, and not again by the next.
    #[test]
    fn what_an_open_found_is_said_once() {
        let short = ShortKeyring::new(Generation::FIRST, 3, 1, 0);
        let found = FoundOpening::new(Some(short));
        assert_eq!(found.said_with(None), Some(short));
        assert_eq!(found.said_with(None), None);
    }

    // KL-15: a loss established outranks a replica Storage only did not hand
    // over, whichever read found it.
    #[test]
    fn the_graver_finding_is_said() {
        let lost = ShortKeyring::new(Generation::FIRST, 3, 1, 0);
        let unfetched = ShortKeyring::new(Generation::FIRST, 3, 0, 1);
        assert_eq!(
            FoundOpening::new(Some(unfetched)).said_with(Some(lost)),
            Some(lost)
        );
        assert_eq!(
            FoundOpening::new(Some(lost)).said_with(Some(unfetched)),
            Some(lost)
        );
    }
}
