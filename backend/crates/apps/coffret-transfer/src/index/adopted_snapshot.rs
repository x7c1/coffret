use super::Index;
use anyhow::{Context, Result};

impl Index {
    /// The Snapshot the catalog was last restored from, where it was ever
    /// restored from one rather than only replayed.
    pub fn adopted_snapshot(&self) -> Result<Option<String>> {
        self.connection
            .query_row("SELECT adopted_snapshot FROM checkpoint", [], |row| {
                row.get(0)
            })
            .context("cannot read which Snapshot the catalog was restored from")
    }
}
