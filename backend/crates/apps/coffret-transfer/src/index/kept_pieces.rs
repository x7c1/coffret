use super::{unsigned, Index, Piece};
use anyhow::{Context, Result};

impl Index {
    /// The pieces of the manifest this device keeps.
    pub fn kept_pieces(&self) -> Result<Vec<Piece>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT generation, digest, list_generation FROM snapshot_pieces \
                 ORDER BY first_path",
            )
            .context("cannot read the Index's kept pieces")?;
        let rows = statement
            .query_map([], |row| {
                Ok(Piece {
                    generation: unsigned(row, 0)?,
                    digest: row.get(1)?,
                    list_generation: unsigned(row, 2)?,
                })
            })
            .context("cannot read the Index's kept pieces")?
            .collect::<rusqlite::Result<Vec<_>>>()
            .context("cannot read a kept piece")?;
        Ok(rows)
    }
}
