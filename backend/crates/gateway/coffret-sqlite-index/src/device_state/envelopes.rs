use std::collections::{BTreeMap, BTreeSet};

use coffret_model::{ContainerId, ContainerKeyStatus, Generation};
use coffret_usecase::device_state::{CommittedEnvelopes, KeptEnvelope, VerifiedReplica};
use coffret_usecase::IndexResult;
use rusqlite::{params, Connection};

use crate::error::{classify, negative, unreadable_model};
use crate::query::{collect, first};
use crate::{library_state, rows};

/// Keeps the envelopes the key tables of `envelopes` map the current
/// Containers to, beside the rows still taken from a live segment, where the
/// checkpoint stands on the live segments they were read under (spec: KL-19,
/// KL-20). Answers whether it kept them.
///
/// The rows of a Container no longer current, of a segment no longer live, or
/// of another epoch are dropped first, so a row never names a segment the
/// catalog does not stand on.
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
    let epoch = rows::to_integer(
        OPERATION,
        "master_key_epoch",
        envelopes.master_key_epoch.get(),
    )?;
    connection
        .execute(
            "DELETE FROM container_envelopes
             WHERE master_key_epoch != ?1
                OR keyring_generation NOT IN (SELECT generation FROM keyring_segments)
                OR container_id NOT IN (SELECT id FROM containers)",
            params![epoch],
        )
        .map_err(classify(OPERATION))?;
    // Only a Container the catalog holds is kept: the join leaves out an
    // element for any other, which a segment may still carry (spec: KL-20).
    let mut statement = connection
        .prepare(
            "INSERT OR REPLACE INTO container_envelopes
                 (container_id, envelope, keyring_generation, master_key_epoch)
             SELECT id, ?2, ?3, ?4 FROM containers WHERE id = ?1",
        )
        .map_err(classify(OPERATION))?;
    for (generation, table) in &envelopes.tables {
        let generation = rows::to_integer(OPERATION, "keyring_generation", generation.get())?;
        for element in table.elements() {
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
    }
    Ok(true)
}

/// How many current Containers keep a row taken from each live segment, under
/// the checkpoint's epoch (spec: KL-19, KL-20).
pub(crate) fn kept_envelope_counts(
    connection: &Connection,
) -> IndexResult<BTreeMap<Generation, u64>> {
    const OPERATION: &str = "counting the kept Key Envelopes";
    let Some(checkpoint) = library_state::checkpoint(connection)? else {
        return Ok(BTreeMap::new());
    };
    let epoch = rows::to_integer(
        OPERATION,
        "master_key_epoch",
        checkpoint.master_key_epoch().get(),
    )?;
    let counted = collect(
        connection,
        "SELECT keyring_generation, count(*) FROM container_envelopes
         WHERE master_key_epoch = ?1
           AND keyring_generation IN (SELECT generation FROM keyring_segments)
           AND container_id IN (SELECT id FROM containers)
         GROUP BY keyring_generation",
        params![epoch],
        OPERATION,
        |row| {
            let generation: i64 = row.get(0).map_err(classify(OPERATION))?;
            let count: i64 = row.get(1).map_err(classify(OPERATION))?;
            let generation = u64::try_from(generation)
                .map_err(|_| negative(OPERATION, "keyring_generation", generation))?;
            let generation = Generation::new(generation).map_err(unreadable_model(OPERATION))?;
            let count = u64::try_from(count).map_err(|_| negative(OPERATION, "count", count))?;
            Ok((generation, count))
        },
    )?;
    Ok(counted.into_iter().collect())
}

/// The Keyring replicas this device verified, by name (spec: KL-11).
pub(crate) fn verified_replicas(
    connection: &Connection,
) -> IndexResult<BTreeMap<String, VerifiedReplica>> {
    Ok(collect(
        connection,
        "SELECT * FROM verified_replicas",
        [],
        "reading the verified Keyring replicas",
        rows::verified_replica,
    )?
    .into_iter()
    .collect())
}

/// Keeps `replicas` in place of every verified replica kept before
/// (spec: KL-11).
pub(crate) fn keep_verified_replicas(
    connection: &Connection,
    replicas: &BTreeMap<String, VerifiedReplica>,
) -> IndexResult<()> {
    const OPERATION: &str = "keeping the verified Keyring replicas";
    connection
        .execute("DELETE FROM verified_replicas", [])
        .map_err(classify(OPERATION))?;
    let mut statement = connection
        .prepare(
            "INSERT INTO verified_replicas (name, provider_hash, elements) VALUES (?1, ?2, ?3)",
        )
        .map_err(classify(OPERATION))?;
    for (name, replica) in replicas {
        statement
            .execute(params![
                name,
                replica.provider_hash.as_str(),
                rows::to_integer(OPERATION, "elements", replica.elements)?,
            ])
            .map_err(classify(OPERATION))?;
    }
    Ok(())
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
