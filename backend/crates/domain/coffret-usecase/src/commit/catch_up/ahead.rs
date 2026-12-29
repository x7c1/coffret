//! Reading the Journal records a walk is certain to want, several at once.

use std::pin::Pin;

use coffret_format::DecodedControlObject;
use coffret_model::{ControlObjectName, Generation};
use futures_util::stream::{self, Stream, StreamExt};

use super::Reading;
use crate::commit::commit_error::CommitResult;
use crate::commit::control_object::READ_AT_ONCE;

type Opened = CommitResult<Option<DecodedControlObject>>;

/// The heads past the newest Snapshot, read ahead of the walk down them.
///
/// Every one of them is wanted whatever the walk finds: as the checkpoint it
/// stops at, or as a record the replay applies (spec: CK-9). So they are asked
/// for [`READ_AT_ONCE`] at a time rather than each after the last was answered,
/// which is what a device joining a Library would otherwise spend its time
/// waiting on. What is below the newest Snapshot is not read ahead: the walk
/// most likely stops there and wants none of it.
///
/// They come out in the order they were asked for, newest first, so the walk
/// meets each object, and each refusal, where it would have reading one at a
/// time.
pub(super) struct Ahead<'a> {
    names: std::vec::IntoIter<ControlObjectName>,
    coming: Pin<Box<dyn Stream<Item = Opened> + Send + 'a>>,
}

impl<'a> Ahead<'a> {
    /// Reads the heads at `generations`, in that order.
    pub(super) fn of(reading: &'a Reading<'a>, generations: &[Generation]) -> Self {
        let names: Vec<ControlObjectName> = generations
            .iter()
            .map(|generation| ControlObjectName::head(*generation))
            .collect();
        let reads: Vec<_> = names
            .iter()
            .cloned()
            .map(|name| async move { reading.open(&name).await })
            .collect();
        Self {
            names: names.into_iter(),
            coming: Box::pin(stream::iter(reads).buffered(READ_AT_ONCE)),
        }
    }

    /// What `name` opened to, where it is the next one read ahead, and `None`
    /// where it is none of them.
    pub(super) async fn take(&mut self, name: &ControlObjectName) -> Option<Opened> {
        if self.names.as_slice().first() != Some(name) {
            return None;
        }
        self.names.next();
        self.coming.next().await
    }
}
