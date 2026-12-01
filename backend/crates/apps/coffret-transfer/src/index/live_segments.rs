use super::{unsigned, Index, Segment};
use anyhow::{Context, Result};

impl Index {
    /// The live Keyring segments at the Index's head.
    pub fn live_segments(&self) -> Result<Vec<Segment>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT generation, set_digest, replica_count FROM keyring_segments \
                 ORDER BY generation",
            )
            .context("cannot read the Index's live Keyring segments")?;
        let rows = statement
            .query_map([], |row| {
                Ok(Segment {
                    generation: unsigned(row, 0)?,
                    set_digest: row.get(1)?,
                    replica_count: unsigned(row, 2)?,
                })
            })
            .context("cannot read the Index's live Keyring segments")?
            .collect::<rusqlite::Result<Vec<_>>>()
            .context("cannot read a live Keyring segment")?;
        Ok(rows)
    }
}
