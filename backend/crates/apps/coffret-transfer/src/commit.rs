//! `commit`: what one commit wrote, and the Library's live Keyring after it.

use crate::index::Index;
use crate::listing::{keyring_segment, Object, Role, Tally};
use crate::live_keyring::live_keyring;
use crate::read_listing;
use crate::report::{counted, print_written, shown};
use anyhow::Result;
use std::path::Path;

pub fn run(before: &Path, after: &Path, index: &Path) -> Result<()> {
    let (before, after) = (read_listing(before)?, read_listing(after)?);
    let index = Index::open(index)?;
    let written = after.written_since(&before);
    print_written(&written);
    let replicas: Vec<&Object> = written
        .iter()
        .copied()
        .filter(|object| object.role() == Role::Keyring)
        .collect();
    println!(
        "   {:<44}{}  ({})",
        "Keyring written by the commit",
        shown(Tally::of(replicas.iter().copied())),
        counted(segments_of(&replicas), "segment")
    );
    let live = live_keyring(&after, &index)?;
    println!(
        "   {:<44}{}  ({})",
        "the Library's live Keyring",
        shown(live.tally),
        counted(live.segments, "segment")
    );
    println!(
        "   {:<44}{:>7}",
        "Containers in the catalog",
        index.containers()?
    );
    Ok(())
}

/// How many segments `replicas` are replicas of: the segment a commit adds,
/// and one more for each a merge or a rebuild wrote with it.
fn segments_of(replicas: &[&Object]) -> usize {
    replicas
        .iter()
        .filter_map(|object| keyring_segment(object.name()))
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::testing::listing_of;

    #[test]
    fn counts_the_segments_the_replicas_are_of() {
        let written = listing_of(&[
            ("key-9-cd-r0-of-3.cfrt", 10),
            ("key-9-cd-r1-of-3.cfrt", 10),
            ("key-9-cd-r2-of-3.cfrt", 10),
            ("key-9-ef-r0-of-3.cfrt", 10),
            ("key-10-ab-r0-of-3.cfrt", 10),
        ]);
        let replicas: Vec<&Object> = written.objects().collect();
        assert_eq!(segments_of(&replicas), 3);
    }
}
