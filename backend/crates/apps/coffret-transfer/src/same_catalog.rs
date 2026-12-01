//! `same-catalog`: whether two devices' Indexes hold the same catalog.

use crate::index::Index;
use anyhow::{bail, Result};
use std::path::Path;

pub fn run(index: &Path, joined: &Path) -> Result<()> {
    let seeded = Index::open(index)?.catalog()?;
    let joined = Index::open(joined)?;
    let joined_rows = joined.catalog()?;
    if seeded != joined_rows {
        let differing = seeded
            .iter()
            .zip(&joined_rows)
            .position(|(a, b)| a != b)
            .unwrap_or(seeded.len().min(joined_rows.len()));
        bail!(
            "the joined device's catalog is not the seeding device's: {} Entries against \
             {}, first differing at row {differing}",
            joined_rows.len(),
            seeded.len()
        );
    }
    let restored = match joined.adopted_snapshot()? {
        Some(snapshot) => format!("restored from {snapshot}"),
        None => "replayed from the Journal alone, from no Snapshot".to_owned(),
    };
    println!(
        "   {:<44}{} Entries, Entry for Entry the seeding device's; {restored}",
        "the joined device's catalog",
        joined_rows.len()
    );
    Ok(())
}
