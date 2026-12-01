//! What the device's Index says about the Library, read-only.
//!
//! Only what a listing cannot say: which Keyring segments are live (a listing
//! also holds replicas of segments a merge has replaced, until a prune takes
//! them), which pieces the manifest this device kept lists, how many
//! Containers the catalog holds, and the catalog itself, for comparing two
//! devices'.

mod adopted_snapshot;
mod catalog;
mod containers;
mod kept_pieces;
mod live_segments;

mod catalog_row;
pub use catalog_row::CatalogRow;

mod piece;
pub use piece::Piece;

mod segment;
pub use segment::Segment;

#[cfg(test)]
pub(crate) mod testing;

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

/// An Index file opened read-only.
pub struct Index {
    connection: Connection,
}

impl Index {
    pub fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("cannot open the Index {} read-only", path.display()))?;
        connection
            .pragma_update(None, "query_only", true)
            .context("cannot make the Index connection query-only")?;
        Ok(Self { connection })
    }
}

/// A column the Index holds as a non-negative integer.
fn unsigned(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(column)?;
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_listing_cannot_say() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let path = testing::index_with(
            dir.path(),
            "index.sqlite",
            "INSERT INTO keyring_segments VALUES (7, 3, 'ab'), (3, 3, 'cd');
             INSERT INTO snapshot_pieces VALUES ('B', 4, 'ee', 10, 9), ('A', 9, 'ff', 5, 9);
             INSERT INTO catalog_counts VALUES (0, 42);
             INSERT INTO checkpoint VALUES (0, 'idx-9.cfrt');
             INSERT INTO entries VALUES
               ('b', 'b', x'02', 0, 0, 1, 1, NULL, 1, x'00', NULL),
               ('a', 'a', x'01', 0, 0, 1, 1, 5, 1, x'00', 'image/jpeg');",
        );
        let before = std::fs::read(&path).expect("the file");
        let index = Index::open(&path).expect("opened");
        assert_eq!(
            index.live_segments().expect("segments"),
            [
                Segment {
                    generation: 3,
                    set_digest: "cd".to_owned(),
                    replica_count: 3
                },
                Segment {
                    generation: 7,
                    set_digest: "ab".to_owned(),
                    replica_count: 3
                },
            ]
        );
        let pieces = index.kept_pieces().expect("pieces");
        assert_eq!(
            pieces.iter().map(Piece::name).collect::<Vec<_>>(),
            ["piece-9-ff.cfrt", "piece-4-ee.cfrt"]
        );
        assert_eq!(index.containers().expect("count"), 42);
        assert_eq!(
            index.adopted_snapshot().expect("adopted").as_deref(),
            Some("idx-9.cfrt")
        );
        let catalog = index.catalog().expect("catalog");
        assert_eq!(
            catalog.iter().map(|row| row.0.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        drop(index);
        assert_eq!(
            std::fs::read(&path).expect("the file"),
            before,
            "nothing written"
        );
    }
}
