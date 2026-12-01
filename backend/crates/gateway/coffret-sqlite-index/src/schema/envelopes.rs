use coffret_usecase::IndexResult;
use rusqlite::{Connection, TransactionBehavior};

use super::{stamp, unsupported, ENVELOPES_DDL, SCHEMA_VERSION};
use crate::error::classify;

/// Brings a layout-23 file to this one, keeping every row it holds: it gains
/// the table of the Key Envelopes this device keeps, empty (spec: KL-19), and
/// the tables of kept pieces layout 25 added, empty (spec: FM-16).
///
/// Empty rather than filled: the envelopes are on Storage, in the committed
/// Keyring, and nothing in the file holds them. The next catch-up that moves
/// the catalog fills the table, and a fetch before that finds no row for the
/// Container it opens, reads the Keyring as a build before this one did, and
/// fills it then.
///
/// One `BEGIN IMMEDIATE` covers it, from re-reading the stamp to writing the
/// new one, for the reason the other upgrades are one: a second process opening
/// the file at the same moment reads the stamp the first left and does
/// nothing, and a crash part-way leaves the layout-23 file as it was.
pub(super) fn upgrade(connection: &mut Connection) -> IndexResult<()> {
    const OPERATION: &str = "adding the kept Key Envelopes to an older layout";
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(classify(OPERATION))?;
    match stamp(&transaction)? {
        SCHEMA_VERSION => return Ok(()),
        23 => {}
        found => return Err(unsupported(found)),
    }
    add_the_table(&transaction)?;
    super::pieces::add_the_tables(&transaction)?;
    super::segments::move_the_keyring(&transaction)?;
    transaction
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(classify("stamping the Index file's schema version"))?;
    transaction.commit().map_err(classify(OPERATION))
}

/// Lays out the table of kept Key Envelopes, empty, inside the caller's
/// transaction: the step every older layout that keeps its catalog takes on
/// its way to this one.
pub(super) fn add_the_table(transaction: &Connection) -> IndexResult<()> {
    transaction
        .execute_batch(ENVELOPES_DDL)
        .map_err(classify("laying out the kept Key Envelopes"))
}
