use std::fmt;

use coffret_usecase::{Progress, Step};

/// Who a join tells how far it has got in reading the Library's catalog, which
/// is what most of a join's time goes to on a device that holds nothing of the
/// Library.
///
/// Every step is one of [`Phase::CatchingUp`](crate::Phase::CatchingUp). A step
/// whose count is complete says that everything was read, and that this device's
/// catalog is taking it in.
pub struct JoinProgress(Box<dyn Fn(Step) + Send + Sync>);

impl JoinProgress {
    /// Told to nobody.
    pub fn unwatched() -> Self {
        Self::by(|_| {})
    }

    /// Told to `record`, which must not block, fail or panic ([`Progress`]).
    pub fn by(record: impl Fn(Step) + Send + Sync + 'static) -> Self {
        Self(Box::new(record))
    }
}

impl Progress for JoinProgress {
    fn step(&self, step: Step) {
        (self.0)(step);
    }
}

impl fmt::Debug for JoinProgress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JoinProgress")
    }
}
