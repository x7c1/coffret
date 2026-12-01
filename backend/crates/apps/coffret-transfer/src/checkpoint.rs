//! `checkpoint`: what one checkpoint wrote, and the Library's current
//! Snapshot after it.

use crate::index::Index;
use crate::listing::{Role, Tally};
use crate::read_listing;
use crate::report::{counted, print_written, shown};
use crate::snapshot::current_snapshot;
use anyhow::Result;
use std::path::Path;

pub fn run(before: &Path, after: &Path, index: &Path) -> Result<()> {
    let (before, after) = (read_listing(before)?, read_listing(after)?);
    let index = Index::open(index)?;
    let written = after.written_since(&before);
    print_written(&written);
    let checkpoint = Tally::of(
        written
            .iter()
            .copied()
            .filter(|object| matches!(object.role(), Role::Checkpoint | Role::Piece)),
    );
    let pieces = written
        .iter()
        .filter(|object| object.role() == Role::Piece)
        .count();
    println!(
        "   {:<44}{}  (the manifest and {})",
        "written by the checkpoint",
        shown(checkpoint),
        counted(pieces, "piece")
    );
    let snapshot = current_snapshot(&after, &index.kept_pieces()?)?;
    println!(
        "   {:<44}{}  ({} and {})",
        "the Library's current Snapshot",
        shown(snapshot.tally),
        snapshot.manifest,
        counted(snapshot.pieces, "piece")
    );
    Ok(())
}
