use coffret_model::{EntryLocation, EntryPath};
use coffret_usecase::IndexResult;
use rusqlite::{params, Connection};

use crate::query::collect;
use crate::rows;

const BETWEEN: &str = "SELECT * FROM entries WHERE path >= ?1 AND path < ?2 ORDER BY path";
const FROM: &str = "SELECT * FROM entries WHERE path >= ?1 ORDER BY path";
const BEFORE: &str = "SELECT * FROM entries WHERE path < ?1 ORDER BY path";
const EVERY: &str = "SELECT * FROM entries ORDER BY path";

/// Every current Entry from `from` on and before `before`, ordered by Entry
/// Path bytes: one range of an Index Snapshot piece (spec: EP-3, FM-16).
///
/// One statement for each shape of range rather than one with optional
/// bounds, so that each reads its range off the primary key.
pub(crate) fn entries_between(
    connection: &Connection,
    from: Option<&EntryPath>,
    before: Option<&EntryPath>,
) -> IndexResult<Vec<EntryLocation>> {
    const OPERATION: &str = "reading a range of Entries";
    match (from, before) {
        (Some(from), Some(before)) => collect(
            connection,
            BETWEEN,
            params![from.as_str(), before.as_str()],
            OPERATION,
            rows::entry_location,
        ),
        (Some(from), None) => collect(
            connection,
            FROM,
            params![from.as_str()],
            OPERATION,
            rows::entry_location,
        ),
        (None, Some(before)) => collect(
            connection,
            BEFORE,
            params![before.as_str()],
            OPERATION,
            rows::entry_location,
        ),
        (None, None) => collect(connection, EVERY, [], OPERATION, rows::entry_location),
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::{BEFORE, BETWEEN, FROM};
    use crate::query::plan;

    // A bounded range is read off the primary key, never by a scan of every
    // Entry.
    #[test]
    fn a_range_is_read_off_the_key() {
        let mut connection = Connection::open_in_memory().expect("an in-memory database opens");
        crate::schema::prepare(&mut connection).expect("a fresh layout lays out");
        for statement in [BETWEEN, FROM, BEFORE] {
            let steps = plan(&connection, statement);
            assert!(
                steps.iter().all(|step| step.starts_with("SEARCH ")),
                "{statement} reads by {steps:?}"
            );
        }
    }
}
