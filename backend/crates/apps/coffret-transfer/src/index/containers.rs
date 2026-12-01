use super::{unsigned, Index};
use anyhow::{Context, Result};

impl Index {
    /// How many Containers the catalog holds.
    pub fn containers(&self) -> Result<u64> {
        self.connection
            .query_row("SELECT containers FROM catalog_counts", [], |row| {
                unsigned(row, 0)
            })
            .context("cannot read how many Containers the catalog holds")
    }
}
