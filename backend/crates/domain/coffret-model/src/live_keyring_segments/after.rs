use super::LiveKeyringSegments;
use crate::error::{Error, Result};
use crate::keyring_selection::KeyringSelection;

impl LiveKeyringSegments {
    /// The live segments after a Journal record selected `selection`
    /// (spec: FM-15).
    ///
    /// A record of the whole-Keyring form names the whole Keyring, so the live segments
    /// after it are that one generation whatever was live before. A record of
    /// the segment form removes the segments it names, which must be live, and
    /// adds the ones it names, which must each be newer than every segment live
    /// before it: a Keyring's generations are a counter every new set takes the
    /// next number of (spec: FM-13).
    ///
    /// # Errors
    ///
    /// - [`Error::KeyringSegmentNotLive`] where the record removes a segment
    ///   that is not live.
    /// - [`Error::KeyringSegmentNotNewer`] where it adds a segment that is not
    ///   past the newest one live before it.
    pub fn after(&self, selection: &KeyringSelection) -> Result<Self> {
        let change = match selection {
            KeyringSelection::Whole(commitment) => return Ok(Self::single(commitment.clone())),
            KeyringSelection::Segments(change) => change,
        };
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
