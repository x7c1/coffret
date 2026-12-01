use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use coffret_model::{ContainerId, ContainerSummary, EntryLocation, EntryPath};

/// The Entry Paths whose Entry differs between two catalogs: a path one holds
/// and the other does not, or where the two hold different Entries, or one
/// Entry in Containers the two record differently.
///
/// What a restore marks, since it replaces the whole catalog at once and an
/// unchanged range is still unchanged after it (spec: FM-16). Both lists of
/// Entries are in Entry Path order, as the catalog hands them out (spec: EP-3).
pub fn changed_paths(
    before: (&[ContainerSummary], &[EntryLocation]),
    after: (&[ContainerSummary], &[EntryLocation]),
) -> BTreeSet<EntryPath> {
    let by_id = |containers: &[ContainerSummary]| -> BTreeMap<ContainerId, ContainerSummary> {
        containers
            .iter()
            .map(|container| (container.id, container.clone()))
            .collect()
    };
    let (before_containers, after_containers) = (by_id(before.0), by_id(after.0));
    let (mut old, mut new) = (before.1.iter().peekable(), after.1.iter().peekable());
    let mut changed = BTreeSet::new();
    loop {
        match (old.peek(), new.peek()) {
            (None, None) => return changed,
            (Some(gone), None) => {
                changed.insert(gone.path().clone());
                old.next();
            }
            (None, Some(came)) => {
                changed.insert(came.path().clone());
                new.next();
            }
            (Some(gone), Some(came)) => match gone.path().cmp(came.path()) {
                Ordering::Less => {
                    changed.insert(gone.path().clone());
                    old.next();
                }
                Ordering::Greater => {
                    changed.insert(came.path().clone());
                    new.next();
                }
                Ordering::Equal => {
                    if gone != came
                        || before_containers.get(&gone.container_id)
                            != after_containers.get(&came.container_id)
                    {
                        changed.insert(came.path().clone());
                    }
                    old.next();
                    new.next();
                }
            },
        }
    }
}
