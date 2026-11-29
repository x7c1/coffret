//! The Index Snapshot pieces this device keeps, and the ranges of them the
//! catalog has changed in since (spec: FM-16).
//!
//! `snapshot_pieces` holds the list of the latest manifest this device wrote
//! or adopted, and `changed_pieces` marks the pieces whose range a catalog
//! write changed. Every write that changes the catalog's Entries — a replay, a
//! refresh, a restore — calls [`mark`] with the paths it changed, inside its
//! own transaction, so a mark is never missing for a change the catalog holds
//! nor present for one it rolled back.

use std::collections::BTreeSet;
use std::sync::Arc;

use coffret_model::EntryPath;
use coffret_usecase::device_state::{KeptPieceList, KeptPieces};
use coffret_usecase::{IndexError, IndexResult};
use rusqlite::{params, Connection};

use crate::error::{classify, unreadable};
use crate::query::collect;
use crate::{library_state, rows};

/// Marks the range of the kept list `path` falls in: the piece with the
/// greatest first path at or before it, or the first piece where it sorts
/// before every one. Nothing where no list is kept, which reads as every range
/// changed already.
const MARK: &str = "INSERT OR IGNORE INTO changed_pieces (first_path)
     SELECT range FROM (SELECT coalesce(
         (SELECT max(first_path) FROM snapshot_pieces WHERE first_path <= ?1),
         (SELECT min(first_path) FROM snapshot_pieces)) AS range)
     WHERE range IS NOT NULL";

/// Marks the range each of `paths` falls in, inside the caller's transaction
/// (spec: FM-16).
pub(crate) fn mark<'a>(
    connection: &Connection,
    paths: impl IntoIterator<Item = &'a str>,
) -> IndexResult<()> {
    const OPERATION: &str = "marking the changed ranges of the kept Index Snapshot pieces";
    let mut statement = connection
        .prepare_cached(MARK)
        .map_err(classify(OPERATION))?;
    for path in paths {
        statement
            .execute(params![path])
            .map_err(classify(OPERATION))?;
    }
    Ok(())
}

/// The kept list and the ranges of it marked changed, `None` where no piece
/// is kept (spec: FM-16).
pub(crate) fn kept_pieces(connection: &Connection) -> IndexResult<Option<KeptPieces>> {
    const OPERATION: &str = "reading the kept Index Snapshot pieces";
    // One read transaction for both tables, so the marks are of the list read.
    let transaction = connection
        .unchecked_transaction()
        .map_err(classify(OPERATION))?;
    let listed = collect(
        &transaction,
        "SELECT * FROM snapshot_pieces ORDER BY first_path",
        [],
        OPERATION,
        rows::kept_piece,
    )?;
    let changed: BTreeSet<EntryPath> = collect(
        &transaction,
        "SELECT first_path FROM changed_pieces",
        [],
        OPERATION,
        |row| {
            let text: String = row.get(0).map_err(classify(OPERATION))?;
            EntryPath::stored(text).map_err(crate::error::unreadable_model(OPERATION))
        },
    )?
    .into_iter()
    .collect();
    transaction.commit().map_err(classify(OPERATION))?;

    let Some(generation) = listed.first().map(|(_, generation)| *generation) else {
        return Ok(None);
    };
    if let Some((_, other)) = listed.iter().find(|(_, other)| *other != generation) {
        return Err(unreadable(
            OPERATION,
            "pieces of one manifest",
            format!(
                "pieces of the manifests at {} and {}",
                generation.get(),
                other.get()
            ),
        ));
    }
    let list = KeptPieceList::new(
        generation,
        listed.into_iter().map(|(piece, _)| piece).collect(),
    )
    .map_err(|cause| IndexError::UnreadableCatalog {
        operation: OPERATION,
        cause: Arc::new(cause),
    })?;
    Ok(Some(KeptPieces { list, changed }))
}

/// Keeps `list` in place of the kept one and clears every mark, where the
/// catalog stands at the checkpoint `list` is of (spec: FM-16). Answers
/// whether it kept it.
///
/// Inside the caller's transaction, which is an immediate one: the checkpoint
/// read here is the one the list is kept against, and no other process moves
/// it in between (spec: CK-13).
pub(crate) fn keep_pieces(connection: &Connection, list: &KeptPieceList) -> IndexResult<bool> {
    const OPERATION: &str = "keeping the Index Snapshot pieces";
    let at_list = library_state::checkpoint(connection)?
        .is_some_and(|checkpoint| checkpoint.head_generation() == list.generation());
    if !at_list {
        return Ok(false);
    }
    // The marks before the pieces they name.
    connection
        .execute_batch("DELETE FROM changed_pieces; DELETE FROM snapshot_pieces;")
        .map_err(classify(OPERATION))?;
    let list_generation = rows::to_integer(OPERATION, "list_generation", list.generation().get())?;
    let mut statement = connection
        .prepare(
            "INSERT INTO snapshot_pieces
                 (first_path, generation, digest, entry_count, list_generation)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .map_err(classify(OPERATION))?;
    for piece in list.pieces() {
        statement
            .execute(params![
                piece.first_path().as_str(),
                rows::to_integer(OPERATION, "generation", piece.generation().get())?,
                piece.digest(),
                rows::to_integer(OPERATION, "entry_count", piece.entry_count().get())?,
                list_generation,
            ])
            .map_err(classify(OPERATION))?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::MARK;
    use crate::query::plan;

    // The table holds what a piece's name can be: a digest of 64 lowercase
    // hex characters, at least one Entry, and no piece written after the list
    // it is kept in (spec: FM-12, FM-16).
    #[test]
    fn the_table_refuses_a_piece_no_manifest_lists() {
        let mut connection = Connection::open_in_memory().expect("an in-memory database opens");
        crate::schema::prepare(&mut connection).expect("a fresh layout lays out");
        let insert = |generation: i64, digest: &str, count: i64, list: i64| {
            connection.execute(
                "INSERT INTO snapshot_pieces
                     (first_path, generation, digest, entry_count, list_generation)
                 VALUES ('a', ?1, ?2, ?3, ?4)",
                rusqlite::params![generation, digest, count, list],
            )
        };
        let hex = "0123456789abcdef".repeat(4);
        for (generation, digest, count, list) in [
            (1, hex.to_uppercase(), 1, 1),
            (1, format!("{}g", &hex[1..]), 1, 1),
            (1, hex[1..].to_owned(), 1, 1),
            (1, hex.clone(), 0, 1),
            (2, hex.clone(), 1, 1),
        ] {
            assert!(
                insert(generation, &digest, count, list).is_err(),
                "{generation} {digest} {count} {list}"
            );
        }
        insert(1, &hex, 1, 1).expect("a piece a manifest lists is kept");
    }

    // A mark finds its piece on the primary key, never by a scan of the list:
    // every step that reads the list is a search.
    #[test]
    fn a_mark_finds_its_range_by_the_key() {
        let mut connection = Connection::open_in_memory().expect("an in-memory database opens");
        crate::schema::prepare(&mut connection).expect("a fresh layout lays out");
        let steps = plan(&connection, MARK);
        assert!(
            steps
                .iter()
                .filter(|step| step.contains("snapshot_pieces"))
                .all(|step| step.starts_with("SEARCH ")),
            "{MARK} reads by {steps:?}"
        );
    }
}
