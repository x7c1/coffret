use std::sync::{Mutex, OnceLock, PoisonError};

use coffret_usecase::commit::ShortKeyring;
use coffret_usecase::fetch::{EntryFetchOutcome, Publication, UnheldParcel};

/// What opening a Library found that no run has said yet (spec: KL-15).
///
/// Opening a Library its catalog does not name yet catches the catalog up to
/// read the name another device may have given it (spec: FM-15). That catch-up
/// reads the committed Keyring once and keeps the envelopes it read, so the
/// fetches after it open their Containers without reading the set again
/// (spec: KL-19) — and a set it found short would be said by nobody. So the
/// finding waits here for the first run over this open Library whose answer
/// carries what a read of the Keyring found, and is said there, once. A run
/// that writes takes it and says nothing of it: it reads the set itself before
/// it commits and may repair it (spec: KL-11), so the finding may be stale by
/// the time that run ends.
///
/// Taken rather than read, because a process that stays up runs many of them,
/// and the same finding said by each would be one thing told many times.
#[derive(Debug, Default)]
pub struct FoundOpening(Mutex<Option<ShortKeyring>>);

impl FoundOpening {
    /// What the open's catch-up found, waiting to be said.
    ///
    /// Public so that a caller's own cases can stand a Library up as an open
    /// that found the set short would leave it; an open is the only thing in
    /// this crate that makes one.
    pub fn new(short: Option<ShortKeyring>) -> Self {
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
        graver(self.take(), found)
    }

    /// `publication`, told the Entry's answer together with what the open
    /// found.
    ///
    /// A caller waiting on the publication is answered the moment the Entry
    /// is on disk, and the run's own outcome, which comes later, reaches
    /// nobody then; so the open's finding has to go with the answer published,
    /// or it is taken and never said. It goes with the run's outcome too, for
    /// a caller that waits for the whole run instead: only one of the two
    /// reaches any caller, so it is said once (spec: KL-15).
    pub(crate) fn heard_by<'a>(&'a self, publication: &'a dyn Publication) -> SaidOnAnswer<'a> {
        SaidOnAnswer {
            found: self,
            publication,
            opened: OnceLock::new(),
        }
    }
}

/// A publication that hands on what the open found with the Entry's answer
/// ([`FoundOpening::heard_by`]).
pub(crate) struct SaidOnAnswer<'a> {
    found: &'a FoundOpening,
    publication: &'a dyn Publication,
    /// What the open found, once taken: by the answer published, or by the
    /// run's outcome where nothing was published.
    opened: OnceLock<Option<ShortKeyring>>,
}

impl SaidOnAnswer<'_> {
    /// `found`, the run's own finding about the Keyring, together with what
    /// the open found, as [`FoundOpening::said_with`] has it.
    pub(crate) fn said_with(&self, found: Option<ShortKeyring>) -> Option<ShortKeyring> {
        graver(self.opened(), found)
    }

    fn opened(&self) -> Option<ShortKeyring> {
        *self.opened.get_or_init(|| self.found.take())
    }
}

impl Publication for SaidOnAnswer<'_> {
    fn published(&self, outcome: &EntryFetchOutcome) {
        self.publication.published(&EntryFetchOutcome {
            short: self.said_with(outcome.short),
            ..outcome.clone()
        });
    }

    fn unheld(&self, parcel: &UnheldParcel) {
        self.publication.unheld(parcel);
    }
}

/// The graver of two findings about the Keyring: a position established as
/// lost outranks one Storage only did not hand over (spec: KL-15).
fn graver(opened: Option<ShortKeyring>, found: Option<ShortKeyring>) -> Option<ShortKeyring> {
    match (opened, found) {
        (Some(opened), Some(found)) if found.established() && !opened.established() => Some(found),
        (opened, found) => opened.or(found),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use coffret_model::Generation;
    use coffret_usecase::commit::ShortKeyring;
    use coffret_usecase::fetch::{EntryFetch, EntryFetchOutcome, Publication};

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

    // KL-15: a caller answered when the Entry is published is told what the
    // open found then, since the run's own outcome reaches it no more; the
    // outcome carries it too, for a caller that waits for the whole run, and
    // nothing is left for the run after.
    #[test]
    fn what_an_open_found_goes_with_the_answer_published() {
        let short = ShortKeyring::new(Generation::FIRST, 3, 1, 0);
        let found = FoundOpening::new(Some(short));
        let told = Mutex::new(Vec::new());
        let listening = |outcome: &EntryFetchOutcome| {
            told.lock()
                .expect("nothing panics holding it")
                .push(outcome.short);
        };
        let heard = found.heard_by(&listening);

        heard.published(&EntryFetchOutcome::of(EntryFetch::Placed));
        assert_eq!(
            *told.lock().expect("nothing panics holding it"),
            [Some(short)]
        );
        assert_eq!(heard.said_with(None), Some(short));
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
