//! Measures what a change to a large Library transfers to Storage.
//!
//! A commit is meant to write its own batch and the Keyring segment that batch
//! adds, and a checkpoint the Snapshot pieces that changed and a manifest —
//! neither the whole Library's Index or key table. This says how much each
//! actually wrote, from two listings of the bucket taken around it: every
//! object new since the first, or written over, tallied by what it is to the
//! Library (its name says). And it sets the totals they are to be compared
//! with beside them: the Library's live Keyring and its current Snapshot,
//! as the second listing sizes them, with the device's Index saying which
//! objects those are.
//!
//! Three commands, each printing a part of the report:
//!
//! - `commit` — what one commit wrote, and the live Keyring;
//! - `checkpoint` — what one checkpoint wrote, and the current Snapshot;
//! - `same-catalog` — whether a device that joined holds the catalog the
//!   seeding device does, Entry for Entry.
//!
//! The listings are taken by `scripts/lib/large-transfer.sh`, with the AWS CLI;
//! nothing here reaches Storage, and the Index is opened read-only.

mod checkpoint;
mod commit;
mod index;
mod listing;
mod live_keyring;
mod report;
mod same_catalog;
mod snapshot;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use listing::Listing;
use std::path::{Path, PathBuf};

#[derive(Parser)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// What one commit wrote, and the Library's live Keyring after it
    Commit {
        /// The listing taken before the commit
        #[arg(long)]
        before: PathBuf,
        /// The listing taken after it
        #[arg(long)]
        after: PathBuf,
        /// The committing device's Index, standing at the commit's head
        #[arg(long)]
        index: PathBuf,
    },
    /// What one checkpoint wrote, and the Library's current Snapshot after it
    Checkpoint {
        /// The listing taken before the checkpoint
        #[arg(long)]
        before: PathBuf,
        /// The listing taken after it
        #[arg(long)]
        after: PathBuf,
        /// The checkpointing device's Index, which keeps the pieces of the
        /// manifest it wrote
        #[arg(long)]
        index: PathBuf,
    },
    /// Whether two devices' Indexes hold the same catalog
    SameCatalog {
        /// The Index of the device the Library was seeded on
        #[arg(long)]
        index: PathBuf,
        /// The Index of the device that joined
        #[arg(long)]
        joined: PathBuf,
    },
}

fn main() -> Result<()> {
    match Args::parse().command {
        Command::Commit {
            before,
            after,
            index,
        } => commit::run(&before, &after, &index),
        Command::Checkpoint {
            before,
            after,
            index,
        } => checkpoint::run(&before, &after, &index),
        Command::SameCatalog { index, joined } => same_catalog::run(&index, &joined),
    }
}

fn read_listing(path: &Path) -> Result<Listing> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read the listing {}", path.display()))?;
    Listing::parse(&text).with_context(|| format!("in the listing {}", path.display()))
}
