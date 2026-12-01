use coffret_usecase::IndexResult;
use rusqlite::{Connection, TransactionBehavior};

use super::{stamp, unsupported, PIECES_DDL, SCHEMA_VERSION};
use crate::error::classify;

/// Brings a layout-24 file to this one, keeping every row it holds: it gains
/// the tables of the Index Snapshot pieces this device keeps and of the ranges
/// of them the catalog has changed in, both empty (spec: FM-16).
///
/// Empty rather than filled: no build before this one kept a manifest's list,
/// and nothing in the file says which pieces a checkpoint was made of. No list
/// reads as every range changed, so the first checkpoint that writes pieces
/// writes every one of them, and keeps its list.
///
/// One `BEGIN IMMEDIATE` covers it, from re-reading the stamp to writing the
/// new one, for the reason the other upgrades are one: a second process opening
/// the file at the same moment reads the stamp the first left and does
/// nothing, and a crash part-way leaves the layout-24 file as it was.
pub(super) fn upgrade(connection: &mut Connection) -> IndexResult<()> {
    const OPERATION: &str = "adding the kept Index Snapshot pieces to an older layout";
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(classify(OPERATION))?;
    match stamp(&transaction)? {
        SCHEMA_VERSION => return Ok(()),
        24 => {}
        found => return Err(unsupported(found)),
    }
    add_the_tables(&transaction)?;
    super::segments::move_the_keyring(&transaction)?;
    transaction
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(classify("stamping the Index file's schema version"))?;
    transaction.commit().map_err(classify(OPERATION))
}

/// Lays out the tables of kept pieces and changed ranges, empty, inside the
/// caller's transaction: the step every older layout that keeps its catalog
/// takes on its way to this one.
pub(super) fn add_the_tables(transaction: &Connection) -> IndexResult<()> {
    transaction
        .execute_batch(PIECES_DDL)
        .map_err(classify("laying out the kept Index Snapshot pieces"))
}
