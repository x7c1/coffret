use coffret_model::{DepositedAt, EntryPath};
use coffret_usecase::filter::DepositedBook;
use coffret_usecase::IndexResult;
use rusqlite::{params, Connection};

use super::ROOT;
use crate::error::classify;
use crate::query::collect;

/// The folders directly holding files, the newest deposited first and ties by
/// path, the root's (the empty path) first: the books, in the order the index
/// on their deposit times holds them.
pub(super) const RECENT_BOOKS: &str = "SELECT path, deposited_at FROM folder_totals
     WHERE deposited_at IS NOT NULL
     ORDER BY deposited_at DESC, path
     LIMIT ?1";

/// The `most` books deposited last, newest first (spec: LA-41): the first rows
/// of the index on the folders' deposit times, at a cost of the rows answered.
pub(crate) fn recent_books(
    connection: &Connection,
    most: usize,
) -> IndexResult<Vec<DepositedBook>> {
    const OPERATION: &str = "reading the most recent books";
    // SQLite takes a negative limit as no limit, and nothing holds more books
    // than `i64::MAX`.
    let most = i64::try_from(most).unwrap_or(i64::MAX);
    collect(connection, RECENT_BOOKS, params![most], OPERATION, |row| {
        let path: String = row.get(0).map_err(classify(OPERATION))?;
        let deposited_at: i64 = row.get(1).map_err(classify(OPERATION))?;
        let folder = match path.as_str() {
            ROOT => None,
            _ => Some(EntryPath::stored(path).map_err(crate::error::unreadable_model(OPERATION))?),
        };
        Ok(DepositedBook {
            folder,
            deposited_at: DepositedAt::from_unix_seconds(deposited_at),
        })
    })
}
