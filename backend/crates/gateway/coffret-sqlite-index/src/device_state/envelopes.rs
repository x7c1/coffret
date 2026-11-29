use std::collections::{BTreeMap, BTreeSet};

use coffret_model::{ContainerId, ContainerKeyStatus};
use coffret_usecase::device_state::{CommittedEnvelopes, KeptEnvelope};
use coffret_usecase::IndexResult;
use rusqlite::{params, Connection};

use crate::error::classify;
use crate::query::first;
use crate::{library_state, rows};

/// Keeps the envelopes `envelopes` maps the current Containers to, in place of
/// every row kept before, where the checkpoint names its generation
/// (spec: KL-19). Answers whether it kept them.
///
/// Inside the caller's transaction, which is an immediate one: the checkpoint
/// read here is the one the rows are written against, and no other process
/// moves it in between (spec: CK-13).
pub(crate) fn keep_envelopes(
    connection: &Connection,
    envelopes: &CommittedEnvelopes,
) -> IndexResult<bool> {
    const OPERATION: &str = "keeping the committed Key Envelopes";
    let named = library_state::checkpoint(connection)?
        .is_some_and(|checkpoint| envelopes.named_by(&checkpoint));
    if !named {
        return Ok(false);
    }
    connection
        .execute("DELETE FROM container_envelopes", [])
        .map_err(classify(OPERATION))?;
    let generation = rows::to_integer(
        OPERATION,
        "keyring_generation",
        envelopes.keyring.generation().get(),
    )?;
    let epoch = rows::to_integer(
        OPERATION,
        "master_key_epoch",
        envelopes.master_key_epoch.get(),
    )?;
    // Only a Container the catalog holds is kept: the join leaves out an
    // element for any other, which a key table at a commit boundary has none
    // of (spec: KL-7).
    let mut statement = connection
        .prepare(
            "INSERT INTO container_envelopes
                 (container_id, envelope, keyring_generation, master_key_epoch)
             SELECT id, ?2, ?3, ?4 FROM containers WHERE id = ?1",
        )
        .map_err(classify(OPERATION))?;
    for element in envelopes.key_table.elements() {
        let envelope = match &element.key {
            ContainerKeyStatus::Envelope(envelope) => Some(envelope.as_bytes().as_slice()),
            ContainerKeyStatus::KeyLost => None,
        };
        statement
            .execute(params![
                element.container_id.as_bytes().as_slice(),
                envelope,
                generation,
                epoch,
            ])
            .map_err(classify(OPERATION))?;
    }
    Ok(true)
}

/// The kept row of one Container, on the primary key.
pub(super) const ENVELOPE_OF: &str = "SELECT * FROM container_envelopes WHERE container_id = ?1";

/// What this device keeps of the keys of `containers`, each looked up by its
/// ID (spec: KL-19).
pub(crate) fn kept_envelopes(
    connection: &Connection,
    containers: &BTreeSet<ContainerId>,
) -> IndexResult<BTreeMap<ContainerId, KeptEnvelope>> {
    const OPERATION: &str = "reading the kept Key Envelopes";
    let mut found = BTreeMap::new();
    if containers.is_empty() {
        return Ok(found);
    }
    // One read transaction for all of them, so the rows come from one state of
    // the table rather than from either side of another process's write.
    let transaction = connection
        .unchecked_transaction()
        .map_err(classify(OPERATION))?;
    for id in containers {
        if let Some((id, kept)) = first(
            &transaction,
            ENVELOPE_OF,
            params![id.as_bytes().as_slice()],
            OPERATION,
            rows::kept_envelope,
        )? {
            found.insert(id, kept);
        }
    }
    transaction.commit().map_err(classify(OPERATION))?;
    Ok(found)
}
