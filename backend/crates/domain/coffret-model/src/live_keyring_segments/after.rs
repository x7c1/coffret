use super::LiveKeyringSegments;
use crate::error::{Error, Result};
use crate::keyring_segment_change::KeyringSegmentChange;

impl LiveKeyringSegments {
    /// The live segments after a Journal record made `change` to them
    /// (spec: FM-15).
    ///
    /// The record removes the segments it names, which must be live, and adds
    /// the ones it names, which must each be newer than every segment live
    /// before it: a Keyring's generations are a counter every new set takes the
    /// next number of (spec: FM-13).
    ///
    /// # Errors
    ///
    /// - [`Error::KeyringSegmentNotLive`] where the record removes a segment
    ///   that is not live.
    /// - [`Error::KeyringSegmentNotNewer`] where it adds a segment that is not
    ///   past the newest one live before it.
    pub fn after(&self, change: &KeyringSegmentChange) -> Result<Self> {
        let mut segments = self.segments.clone();
        for removed in change.removed() {
            let position = segments
                .iter()
                .position(|segment| segment.generation() == *removed)
                .ok_or(Error::KeyringSegmentNotLive {
                    generation: *removed,
                })?;
            segments.remove(position);
        }
        if let (Some(newest), Some(first)) = (self.newest(), change.added().first()) {
            if first.generation() <= newest {
                return Err(Error::KeyringSegmentNotNewer {
                    generation: first.generation(),
                    newest,
                });
            }
        }
        segments.extend(change.added().iter().cloned());
        Self::new(segments)
    }
}
