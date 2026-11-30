use super::{CatalogRow, Index};
use anyhow::{Context, Result};

impl Index {
    /// Every Entry of the catalog, by path.
    pub fn catalog(&self) -> Result<Vec<CatalogRow>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT path, captured_path, container_id, entry_number, \"offset\", size, \
                 mtime, btime, deposited_at, hash, mime FROM entries ORDER BY path",
            )
            .context("cannot read the Index's entries")?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                ))
            })
            .context("cannot read the Index's entries")?
            .collect::<rusqlite::Result<Vec<_>>>()
            .context("cannot read a row of the Index's entries")?;
        Ok(rows)
    }
}
