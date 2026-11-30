use coffret_usecase::IndexResult;
use rusqlite::{Connection, TransactionBehavior};

use super::{stamp, unsupported, KEYRING_SEGMENTS_DDL, SCHEMA_VERSION, VERIFIED_REPLICAS_DDL};
use crate::error::classify;

/// Brings a layout-25 file to this one, keeping every row it holds: the
/// checkpoint row's one Keyring tuple becomes the one live Keyring segment the
/// checkpoint stands on, and the file gains the table of the Keyring replicas
/// this device verified, empty (spec: KL-11, KL-20).
///
/// One tuple is one segment: a Keyring generation written before segments
/// holds the whole key table, and is read as the one live segment it is, so
/// nothing of the Library needs rewriting. The table of verified replicas is
/// empty because no build before this one recorded what it read: the next
/// commit reads each replica once and records it.
///
/// One `BEGIN IMMEDIATE` covers it, from re-reading the stamp to writing the
/// new one, for the reason the other upgrades are one: a second process
/// opening the file at the same moment reads the stamp the first left and does
/// nothing, and a crash part-way leaves the layout-25 file as it was.
pub(super) fn upgrade(connection: &mut Connection) -> IndexResult<()> {
    const OPERATION: &str = "moving the Keyring tuple of an older layout into its live segments";
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(classify(OPERATION))?;
    match stamp(&transaction)? {
        SCHEMA_VERSION => return Ok(()),
        25 => {}
        found => return Err(unsupported(found)),
    }
    move_the_keyring(&transaction)?;
    transaction
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(classify("stamping the Index file's schema version"))?;
    transaction.commit().map_err(classify(OPERATION))
}

/// Lays out the table of live segments with the checkpoint row's one Keyring
/// tuple in it, takes the tuple's columns off the row, and lays out the table
/// of verified replicas, empty — inside the caller's transaction: the step
/// every older layout that keeps its catalog takes on its way to this one.
pub(super) fn move_the_keyring(transaction: &Connection) -> IndexResult<()> {
    transaction
        .execute_batch(KEYRING_SEGMENTS_DDL)
        .map_err(classify("laying out the live Keyring segments"))?;
    transaction
        .execute_batch(
            "INSERT INTO keyring_segments (generation, replica_count, set_digest)
                 SELECT keyring_generation, keyring_replica_count, keyring_set_digest
                 FROM checkpoint;
             ALTER TABLE checkpoint DROP COLUMN keyring_generation;
             ALTER TABLE checkpoint DROP COLUMN keyring_replica_count;
             ALTER TABLE checkpoint DROP COLUMN keyring_set_digest;",
        )
        .map_err(classify(
            "moving the checkpoint's Keyring tuple into its live segments",
        ))?;
    transaction
        .execute_batch(VERIFIED_REPLICAS_DDL)
        .map_err(classify("laying out the verified Keyring replicas"))
}
