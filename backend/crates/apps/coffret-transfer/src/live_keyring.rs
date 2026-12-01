use crate::index::Index;
use crate::listing::{keyring_segment, Listing, Role, Tally};
use anyhow::{bail, Result};

/// The live Keyring, as a listing sizes it.
#[derive(Debug, PartialEq, Eq)]
pub struct LiveKeyring {
    pub tally: Tally,
    pub segments: usize,
}

/// Every replica `listing` holds of a segment the Index has live. A segment
/// whose replicas are not all listed is refused: the total would be less than
/// the Keyring is.
pub fn live_keyring(listing: &Listing, index: &Index) -> Result<LiveKeyring> {
    let segments = index.live_segments()?;
    let mut tally = Tally::default();
    let mut found = vec![0u64; segments.len()];
    for object in listing.objects() {
        if object.role() != Role::Keyring {
            continue;
        }
        let Some((generation, digest)) = keyring_segment(object.name()) else {
            continue;
        };
        if let Some(at) = segments
            .iter()
            .position(|segment| segment.holds(generation, digest))
        {
            tally.add(object.size);
            found[at] += 1;
        }
    }
    for (segment, found) in segments.iter().zip(found) {
        if found != segment.replica_count {
            bail!(
                "the live Keyring segment of generation {} has {} replicas, and the listing \
                 holds {found} of them",
                segment.generation,
                segment.replica_count
            );
        }
    }
    Ok(LiveKeyring {
        tally,
        segments: segments.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::testing::index_with;
    use crate::listing::testing::listing_of;

    #[test]
    fn the_live_keyring_is_the_replicas_of_the_live_segments_alone() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let index = Index::open(&index_with(
            dir.path(),
            "index.sqlite",
            "INSERT INTO keyring_segments VALUES (4, 2, 'ab'), (9, 2, 'cd');",
        ))
        .expect("opened");
        let after = listing_of(&[
            ("key-4-ab-r1-of-2.cfrt", 100),
            ("key-4-ab-r2-of-2.cfrt", 100),
            ("key-9-cd-r1-of-2.cfrt", 10),
            ("key-9-cd-r2-of-2.cfrt", 10),
            // A segment a merge replaced, still on Storage until a prune.
            ("key-6-ef-r1-of-2.cfrt", 1_000),
            ("trash/key-2-aa-r1-of-2.cfrt", 1_000),
        ]);
        assert_eq!(
            live_keyring(&after, &index).expect("the live Keyring"),
            LiveKeyring {
                tally: Tally {
                    objects: 4,
                    bytes: 220
                },
                segments: 2
            }
        );

        let missing = listing_of(&[("key-4-ab-r1-of-2.cfrt", 100)]);
        assert!(live_keyring(&missing, &index).is_err());
    }
}
