use std::sync::Arc;

use tokio::sync::watch;

use super::{JoinStage, Signal};
use crate::shared::Shared;

/// The turn the one join under way holds, until it settles where it ended.
///
/// Letting go of it without settling is a join that stopped without an answer —
/// a panic — and is told as one, so that no window waits on it for ever.
pub(crate) struct JoinTurn {
    pub(super) shared: Arc<Shared>,
    signal: watch::Receiver<Signal>,
    /// Let go of last, which is what a cancel waits for.
    _ended: watch::Sender<()>,
    settled: bool,
}

impl JoinTurn {
    /// The turn, or `None` where another join holds it.
    pub(super) fn take(shared: &Arc<Shared>) -> Option<Self> {
        let taken = shared.joins.take()?;
        Some(Self {
            shared: Arc::clone(shared),
            signal: taken.signal,
            _ended: taken.ended,
            settled: false,
        })
    }

    /// Comes back once the join is given up.
    pub(super) async fn cancelled(&self) {
        self.told(|signal| signal == Signal::Cancelled).await;
    }

    /// Comes back once the notice was read (`true`) or the join is given up.
    pub(super) async fn acknowledged(&self) -> bool {
        self.told(|signal| signal != Signal::None).await == Signal::Acknowledged
    }

    /// Waits for the join to be told a signal that `is` accepts, and returns it.
    async fn told(&self, is: impl Fn(Signal) -> bool) -> Signal {
        let mut signal = self.signal.clone();
        let told = signal.wait_for(|signal| is(*signal)).await;
        // Its other end is held for as long as this turn is.
        told.map_or(Signal::Cancelled, |signal| *signal)
    }

    /// Ends the join at `stage`.
    pub(super) fn settle(mut self, stage: JoinStage) {
        self.settled = true;
        self.shared.joins.settle(stage);
    }
}

impl Drop for JoinTurn {
    fn drop(&mut self) {
        if !self.settled {
            tracing::error!("a join stopped without an answer");
            self.shared.joins.settle(JoinStage::Refused {
                message: "Joining the Library stopped without an answer. Try again.".to_owned(),
            });
        }
    }
}
