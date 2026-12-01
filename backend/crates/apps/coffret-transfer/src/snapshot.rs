use crate::index::Piece;
use crate::listing::{checkpoint_generation, Listing, Role, Tally};
use anyhow::{bail, Context, Result};

/// The current Snapshot, as a listing sizes it.
#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub tally: Tally,
    pub manifest: String,
    pub pieces: usize,
}

/// The manifest the kept pieces' list belongs to, and every piece it lists;
/// where no piece is kept (the manifest of a Library of no Entries), the newest
/// checkpoint alone.
pub fn current_snapshot(listing: &Listing, kept: &[Piece]) -> Result<Snapshot> {
    let generation = match kept.first() {
        Some(piece) => {
            if kept
                .iter()
                .any(|other| other.list_generation != piece.list_generation)
            {
                bail!("the Index keeps pieces of more than one manifest's list");
            }
            piece.list_generation
        }
        None => listing
            .objects()
            .filter(|object| object.role() == Role::Checkpoint)
            .filter_map(|object| checkpoint_generation(object.name()))
            .max()
            .context("the listing holds no checkpoint")?,
    };
    let manifest = format!("idx-{generation}.cfrt");
    let mut tally = Tally::default();
    tally.add(
        listing
            .named(&manifest)
            .with_context(|| format!("the listing does not hold {manifest}"))?
            .size,
    );
    for piece in kept {
        let name = piece.name();
        tally.add(
            listing
                .named(&name)
                .with_context(|| {
                    format!("the listing does not hold {name}, which {manifest} lists")
                })?
                .size,
        );
    }
    Ok(Snapshot {
        tally,
        manifest,
        pieces: kept.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::testing::listing_of;

    #[test]
    fn the_current_snapshot_is_the_kept_manifest_and_its_pieces() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let kept = [
            Piece {
                generation: 3,
                digest: a.clone(),
                list_generation: 8,
            },
            Piece {
                generation: 8,
                digest: b.clone(),
                list_generation: 8,
            },
        ];
        let after = listing_of(&[
            ("idx-3.cfrt", 50),
            ("idx-8.cfrt", 60),
            (&format!("piece-3-{a}.cfrt"), 1_000),
            (&format!("piece-8-{b}.cfrt"), 2_000),
            // A piece the older manifest listed, left for a prune.
            (&format!("piece-3-{b}.cfrt"), 9_000),
        ]);
        assert_eq!(
            current_snapshot(&after, &kept).expect("the Snapshot"),
            Snapshot {
                tally: Tally {
                    objects: 3,
                    bytes: 3_060
                },
                manifest: "idx-8.cfrt".to_owned(),
                pieces: 2
            }
        );

        // No piece kept: the newest checkpoint, a manifest of no pieces.
        assert_eq!(
            current_snapshot(&after, &[])
                .expect("the Snapshot")
                .manifest,
            "idx-8.cfrt"
        );

        // A piece the list names that Storage does not hold.
        let short = listing_of(&[("idx-8.cfrt", 60), (&format!("piece-8-{b}.cfrt"), 2_000)]);
        assert!(current_snapshot(&short, &kept).is_err());
    }
}
