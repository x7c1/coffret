use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::sync::watch;

use super::{ConsentUrl, JoinStage, Signal};

/// The one join this process may have under way, and where the last one stands.
///
/// Every transition is one step under one lock. No event recorded here names
/// more than the stage's word (spec: EL-1).
#[derive(Default)]
pub(crate) struct Joins(Mutex<State>);

#[derive(Default)]
struct State {
    stage: JoinStage,
    under_way: Option<UnderWay>,
}

/// What is held for as long as a join is under way.
struct UnderWay {
    signal: watch::Sender<Signal>,
    /// Closed once the join has ended and everything it held was let go of.
    ended: watch::Receiver<()>,
    /// The consent page's URL, while the consent is waited for.
    consent: Option<ConsentUrl>,
}

/// What a join holds of its own turn: what it is told, and what tells the
/// others that it has ended.
pub(super) struct Taken {
    pub(super) signal: watch::Receiver<Signal>,
    pub(super) ended: watch::Sender<()>,
}

impl Joins {
    /// Where the join stands.
    pub(crate) fn stage(&self) -> JoinStage {
        self.state().stage.clone()
    }

    /// Whether one is under way.
    pub(crate) fn under_way(&self) -> bool {
        self.state().under_way.is_some()
    }

    /// The consent page's URL, while the join waits for the consent.
    pub(crate) fn consent(&self) -> Option<ConsentUrl> {
        self.state().under_way.as_ref()?.consent.clone()
    }

    /// Tells the join under way that its notice was read, where it waits for
    /// that.
    pub(crate) fn acknowledge(&self) {
        let state = self.state();
        if let (JoinStage::Notice { .. }, Some(under_way)) = (&state.stage, &state.under_way) {
            under_way.signal.send_replace(Signal::Acknowledged);
        }
    }

    /// Gives up the join under way, and comes back once nothing of it is left:
    /// no Library, no account and nothing half built (spec: LA-50).
    ///
    /// Once the join has put its Library on the device, the Library stays. A join
    /// that is not opening it yet, one whose notice is unread for example, ends
    /// without opening it ([`Self::opens`]); one that is already opening it is
    /// left to end by itself.
    pub(crate) async fn cancel(&self) {
        let ended = {
            let state = self.state();
            match (&state.stage, &state.under_way) {
                (JoinStage::Opening, _) | (_, None) => None,
                (_, Some(under_way)) => {
                    under_way.signal.send_replace(Signal::Cancelled);
                    Some(under_way.ended.clone())
                }
            }
        };
        if let Some(mut ended) = ended {
            // Nothing is ever sent: it changes by the join letting go of it.
            while ended.changed().await.is_ok() {}
        }
    }

    /// Takes the one turn there is, or `None` where a join holds it.
    pub(super) fn take(&self) -> Option<Taken> {
        let mut state = self.state();
        if state.under_way.is_some() {
            return None;
        }
        let (signal, told) = watch::channel(Signal::None);
        let (ended, waited) = watch::channel(());
        state.under_way = Some(UnderWay {
            signal,
            ended: waited,
            consent: None,
        });
        state.move_to(JoinStage::Joining);
        Some(Taken {
            signal: told,
            ended,
        })
    }

    /// Moves the join under way on to `stage`.
    pub(super) fn move_to(&self, stage: JoinStage) {
        self.state().move_to(stage);
    }

    /// Has the join wait for the consent asked for at `url`.
    pub(super) fn wait_for_consent(&self, url: ConsentUrl) {
        let mut state = self.state();
        if let Some(under_way) = &mut state.under_way {
            under_way.consent = Some(url);
        }
        state.move_to(JoinStage::Waiting);
    }

    /// Ends the wait for the consent, however it was answered.
    pub(super) fn consent_answered(&self) {
        let mut state = self.state();
        if let Some(under_way) = &mut state.under_way {
            under_way.consent = None;
        }
        state.move_to(JoinStage::Joining);
    }

    /// Moves the join under way on to opening its Library, unless it was given
    /// up first, which this answers `false` to.
    ///
    /// The check and the move are under one lock, as [`Self::cancel`]'s are, so
    /// that a cancel arriving just as the Library is put on the device never
    /// returns with the Library being opened after it.
    pub(super) fn opens(&self) -> bool {
        let mut state = self.state();
        let given_up = state
            .under_way
            .as_ref()
            .is_some_and(|under_way| *under_way.signal.borrow() == Signal::Cancelled);
        if !given_up {
            state.move_to(JoinStage::Opening);
        }
        !given_up
    }

    /// Ends the join under way at `stage`.
    pub(super) fn settle(&self, stage: JoinStage) {
        let mut state = self.state();
        state.under_way = None;
        state.move_to(stage);
    }

    /// The state, for one transition. Every transition leaves it whole, so one
    /// that panicked in another thread left nothing half done.
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn move_to(&mut self, stage: JoinStage) {
        // Once a stage, however often what it says of itself changes.
        if stage.word() != self.stage.word() {
            tracing::info!(kind = "join_stage", stage = stage.word(), "a join moved on");
        }
        self.stage = stage;
    }
}

#[cfg(test)]
mod tests {
    use std::future::{poll_fn, Future};
    use std::pin::pin;
    use std::task::Poll;

    use super::*;

    // LA-50: a cancel that arrives as the join puts its Library here waits for
    // the join to end, and the Library is left there rather than opened.
    #[tokio::test]
    async fn a_join_given_up_before_it_opens_its_library_does_not_open_it() {
        let joins = Joins::default();
        let taken = joins.take().expect("no join is under way");
        let mut cancel = pin!(joins.cancel());
        let waits = poll_fn(|cx| Poll::Ready(cancel.as_mut().poll(cx).is_pending())).await;
        assert!(waits, "it has not ended");

        assert!(!joins.opens());
        assert_eq!(joins.stage(), JoinStage::Joining);
        joins.settle(JoinStage::Idle);
        drop(taken);
        cancel.await;
    }

    // LA-50: one that is opening its Library is past giving up, and nobody
    // waits for the opening.
    #[tokio::test]
    async fn a_join_opening_its_library_is_past_giving_up() {
        let joins = Joins::default();
        let taken = joins.take().expect("no join is under way");
        assert!(joins.opens());
        joins.cancel().await;
        assert_eq!(joins.stage(), JoinStage::Opening);
        assert_eq!(*taken.signal.borrow(), Signal::None);
    }
}
