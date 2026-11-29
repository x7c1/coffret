use std::collections::{BTreeMap, BTreeSet};

use super::LiveKeyringSegments;
use crate::container_id::ContainerId;
use crate::error::{Error, Result};
use crate::key_table::KeyTable;
use crate::keyring_element::KeyringElement;

impl LiveKeyringSegments {
    /// The Library's key table: the union of the live segments' key tables,
    /// restricted to the Containers that are current (spec: KL-7, KL-20).
    ///
    /// `tables` is one key table per live segment, in the order
    /// [`segments`](Self::segments) gives them. An element of a Container that
    /// is not current is ignored: a segment is never rewritten to drop one, so
    /// it may outlive the Container it maps. What a set of live segments has to
    /// do is map every current Container exactly once, and that is what is
    /// refused where it does not.
    ///
    /// # Errors
    ///
    /// - [`Error::KeyringSegmentTablesDoNotMatch`] where `tables` is not one
    ///   key table per live segment.
    /// - [`Error::ContainerInTwoKeyringSegments`] where two live segments map
    ///   one current Container.
    /// - [`Error::CurrentContainerInNoKeyringSegment`] where no live segment
    ///   maps a current Container.
    pub fn key_table(
        &self,
        tables: &[KeyTable],
        current: &BTreeSet<ContainerId>,
    ) -> Result<KeyTable> {
        if tables.len() != self.segments.len() {
            return Err(Error::KeyringSegmentTablesDoNotMatch {
                segments: self.segments.len(),
                tables: tables.len(),
            });
        }
        let mut union: BTreeMap<ContainerId, KeyringElement> = BTreeMap::new();
        for (segment, table) in self.segments.iter().zip(tables) {
            for element in table.elements() {
                if !current.contains(&element.container_id) {
                    continue;
                }
                if union.insert(element.container_id, *element).is_some() {
                    return Err(Error::ContainerInTwoKeyringSegments {
                        container_id: element.container_id,
                        generation: segment.generation(),
                    });
                }
            }
        }
        if let Some(container_id) = current.iter().find(|id| !union.contains_key(id)) {
            return Err(Error::CurrentContainerInNoKeyringSegment {
                container_id: *container_id,
            });
        }
        KeyTable::new(union.into_values().collect())
    }
}
