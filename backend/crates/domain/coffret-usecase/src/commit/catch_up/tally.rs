//! Counting what a catch-up reads, for whoever waits at it.

use crate::progress::{Phase, Progress, Step};

/// How many objects one catch-up has read of those it is to read, reported as
/// steps of [`Phase::CatchingUp`].
///
/// How many there are is known in two parts: the records past the newest
/// Snapshot from the listing, and the Snapshot's pieces from its manifest,
/// which is read after those records. So where there is a Snapshot, no total is
/// reported before its manifest is in hand: a count of the records alone would
/// have to go back as the pieces are added.
pub(super) struct Tally<'a> {
    progress: &'a dyn Progress,
    done: usize,
    total: usize,
    /// Whether everything to read is in `total`.
    counted: bool,
    reported: Option<(usize, usize)>,
}

impl<'a> Tally<'a> {
    /// Nothing read yet of `records`, and of the pieces of a Snapshot where
    /// `then_a_snapshot` is to be read after them.
    pub(super) fn of(progress: &'a dyn Progress, records: usize, then_a_snapshot: bool) -> Self {
        progress.step(Step::begun(Phase::CatchingUp));
        let mut tally = Self {
            progress,
            done: 0,
            total: records,
            counted: !then_a_snapshot,
            reported: None,
        };
        tally.report();
        tally
    }

    /// `pieces` more are to be read, and nothing after them that is known of.
    pub(super) fn expects(&mut self, pieces: usize) {
        self.total += pieces;
        self.counted = true;
        self.report();
    }

    /// One more was read.
    pub(super) fn read_one(&mut self) {
        self.done += 1;
        self.report();
    }

    /// Reports the count, where it is known and says more was done than the
    /// last one did.
    ///
    /// A Snapshot stepped over for an older one adds that one's pieces
    /// (spec: CK-9), and nothing is reported until the reading comes back to
    /// where it was.
    fn report(&mut self) {
        let further = self
            .reported
            .is_none_or(|(done, total)| done * self.total < self.done * total);
        if self.counted && self.total > 0 && further {
            self.reported = Some((self.done, self.total));
            self.progress
                .step(Step::new(Phase::CatchingUp, self.done, self.total));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorded_progress::Recording;

    /// What a tally counted by `count` reported after saying it had begun.
    fn reported(count: impl FnOnce(&dyn Progress)) -> Vec<(usize, Option<usize>)> {
        let recording = Recording::default();
        count(&recording);
        let steps = recording.steps();
        assert_eq!(steps[0], Step::begun(Phase::CatchingUp));
        steps[1..]
            .iter()
            .map(|step| (step.done, step.total))
            .collect()
    }

    #[test]
    fn no_total_is_reported_before_the_pieces_are_known() {
        let steps = reported(|progress| {
            let mut tally = Tally::of(progress, 1, true);
            tally.read_one();
            tally.expects(2);
            tally.read_one();
            tally.read_one();
        });
        assert_eq!(steps, [(1, Some(3)), (2, Some(3)), (3, Some(3))]);
    }

    #[test]
    fn a_library_without_a_snapshot_is_counted_in_its_records() {
        let steps = reported(|progress| {
            let mut tally = Tally::of(progress, 2, false);
            tally.read_one();
            tally.read_one();
        });
        assert_eq!(steps, [(0, Some(2)), (1, Some(2)), (2, Some(2))]);
    }

    #[test]
    fn the_count_never_goes_back() {
        let steps = reported(|progress| {
            let mut tally = Tally::of(progress, 0, true);
            tally.expects(2);
            tally.read_one();
            // Stepped over, and the older one has pieces of its own.
            tally.expects(2);
            tally.read_one();
            tally.read_one();
        });
        assert_eq!(steps, [(0, Some(2)), (1, Some(2)), (3, Some(4))]);
    }
}
