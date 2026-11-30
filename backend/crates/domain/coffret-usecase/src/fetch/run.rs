use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use coffret_model::{ContainerId, ContainerKeyStatus, ContainerSummary, KeyEnvelope, KeyTable};
use tracing::info;

use crate::commit::{catch_up, keep_caught_up, read_committed};
use crate::fetch::container_keys::{container_keys, graver};
use crate::fetch::fetch_error::{FetchError, FetchResult};
use crate::fetch::fetch_outcome::FetchOutcome;
use crate::fetch::fetch_request::FetchRequest;
use crate::fetch::let_go::{let_go_departed, let_go_parcels};
use crate::fetch::placement::publish_all;
use crate::fetch::reading::Reading;
use crate::fetch::storage_reads::Origin;
use crate::fetch::surfaced::Surfaced;
use crate::fetch::target::Target;
use crate::fetch::{container, select, translate};
use crate::progress::{Phase, Step};
use crate::refused_root::RefusedRoot;
use crate::relocate::{relocate_waiting, LocalDisk, Relocation};
use crate::sync::{complete_after_catch_up, PendingWork};

/// Materializes the Library's current Entries into this device's mapped folders.
///
/// The whole path, in the order it has to happen in: catch the Index up to the
/// Library's head (spec: CK-9), complete the bookkeeping of a batch of this
/// device's the catch-up found committed (spec: OC-7), relocate this device's
/// files of Entries a rename gave another path (spec: EP-10), let the mappings
/// say where each current Entry would go (spec: EP-9), decide per Entry
/// whether this device may write there (spec: EP-10, EP-11), open each needed
/// Container with the envelope this device keeps of the committed Keyring the
/// caught-up checkpoint names, reading that Keyring where it keeps none
/// (spec: KL-1, KL-3, KL-19), fetch
/// each needed Container once (spec: PK-16), verify what came back twice over
/// (spec: FM-15, CP-11), and place the files (spec: EP-11).
///
/// The catch-up comes first and its failure fails the run. A fetch is a claim
/// about what the Library currently holds, and one that served an Index it had
/// not brought to the head would be answering from a catalog it knew might be
/// stale — on a fresh device, from no catalog at all. That is also what lets a
/// second enrolled device fetch with an empty Index: catching up there is
/// restore-from-newest-checkpoint plus replay, and neither step opens a
/// Container (spec: CK-9, RV-1, RV-5).
///
/// Nothing is placed that has not been verified, and nothing is passed over
/// silently. Every half is in the outcome: [`FetchOutcome::fetched`] is what is
/// now on disk, [`FetchOutcome::surfaced`] is every Entry the run declined and
/// why, and [`FetchOutcome::refused`] is every mapping whose root is not the
/// root it was recorded against. A run that returns successfully with findings
/// in it has *not* made the folder a copy of the Library (spec: EP-11, EP-13).
///
/// A mapped root that will not vouch for itself costs the mappings recorded
/// against it and nothing else, the way a key-lost Container costs its own
/// Entries: the check happens where the placement happens, on the root handle
/// the write would have gone through, so the refusal arrives once per mapping
/// and the device's mappings standing elsewhere are placed into as usual
/// (spec: EP-13).
///
/// A Container the committed Keyring records no key for is reported unreadable and
/// costs its own Entries and nothing else: the rest of the run fetches and
/// places as usual (spec: KL-7, KL-17, RV-2). What does stop the run is an
/// object that is not what the catalog says it is — the integrity verdicts are
/// about the Library's own consistency, not about one file's availability, and
/// carrying on past one would place files on the strength of a catalog that has
/// just been shown wrong.
pub async fn fetch_folders(request: FetchRequest<'_>) -> FetchResult<FetchOutcome> {
    let FetchRequest {
        store,
        index,
        keys,
        destinations,
        roots,
        relocations,
        trash,
        spool,
        parcels,
        prefix,
        now,
        progress,
        policy,
    } = request;

    // Said before it starts rather than counted through it: what the catch-up
    // has to replay is known only as it is read, and a fetch straight after a
    // join replays the whole Journal before the first Container is asked for.
    progress.step(Step::begun(Phase::CatchingUp));
    let caught = catch_up(store, index, keys.control(), &policy.retry).await?;
    // Where the catalog moved, the envelopes of the generation it reached are
    // read and kept on this device, which is the read the fetch would
    // otherwise make below (spec: KL-19).
    let caught_short = keep_caught_up(store, index, keys.control(), &policy.retry, &caught).await?;
    // A batch of this device's that the catch-up found committed is this
    // device's own before anything is selected, so the files it carried in are
    // not taken for another's standing where their Entries belong. Before the
    // relocation too, which follows a renamed Entry with a file the completion
    // records as waiting for it (spec: OC-7, EP-10).
    complete_after_catch_up(index, spool, now, PendingWork::Unowned).await;
    // A held parcel whose Container the catch-up took out of the current set
    // serves nothing any more (spec: PK-21).
    let_go_departed(index, &parcels).await?;
    // The files of Entries a rename gave another path follow them before
    // anything is selected, so a place this device's own file was relocated to
    // reads as that file and not as one to fetch (spec: EP-10). The whole of
    // this device's files, whatever prefix narrows the run: a relocation is
    // about the files, and the next run would only meet them again.
    let relocations = relocate_waiting(
        index,
        LocalDisk {
            roots,
            relocations,
            trash,
        },
    )
    .await?;

    let mut outcome = FetchOutcome {
        fetched: Vec::new(),
        containers: Vec::new(),
        skipped: 0,
        // Read here rather than taken from the selection, because it is an
        // answer about the device and not about what this run selected: a
        // device that maps nothing selects nothing whatever the Library holds,
        // and those are two different empty answers (spec: EP-9).
        mappings: index.mappings().await?.len(),
        relocations,
        surfaced: Vec::new(),
        refused: Vec::new(),
        key_lost: Vec::new(),
        // What the catch-up's read of the Keyring found, which is the run's to
        // report whatever it goes on to fetch (spec: KL-15).
        short: caught_short,
    };

    let Some(checkpoint) = index.checkpoint().await? else {
        // A Library that has committed nothing holds no current Entry, so there
        // is nothing to place and no Keyring to open (spec: CP-1, FM-13).
        finished(&outcome);
        return Ok(outcome);
    };

    // Which Entries this device may write, and where: every one of them is a
    // question about a path on disk, and how many there are is what this step
    // is finding out.
    progress.step(Step::begun(Phase::Scanning));
    let selection = select::select(
        index,
        destinations,
        translate::targets(index, prefix.as_ref()).await?,
    )
    .await?;
    outcome.skipped = selection.skipped;
    outcome.surfaced = selection.surfaced;
    if selection.wanted.is_empty() {
        finished(&outcome);
        return Ok(outcome);
    }

    // Which Containers the run wants, each once however many of its Entries
    // are wanted (spec: PK-16).
    let wanted_containers = grouped(selection.wanted);
    let wanted_ids: BTreeSet<ContainerId> = wanted_containers.keys().copied().collect();
    // Opened with the envelopes this device keeps of the generation the
    // checkpoint names, and where it keeps none of some, with the key table
    // read once for the whole run — one valid replica carries a whole live
    // segment, so the count is redundancy and never a quorum (spec: KL-6,
    // KL-19). A read's finding is reported and not held: a fetch writes
    // nothing to the Library, so nothing later in this run examines the set
    // the key table came from. It goes on the outcome as well, for whoever ran
    // the fetch, together with what the catch-up's own read found: the graver
    // of the two, since both are about one set (spec: KL-15).
    let (container_keys, short, _) = container_keys(index, &checkpoint, &wanted_ids, || async {
        let (tables, short) = read_committed(
            store,
            index,
            keys.control(),
            &policy.retry,
            &caught.listing,
            checkpoint.keyring(),
        )
        .await?
        .reported();
        Ok((Arc::new(tables), short, Origin::Read))
    })
    .await?;
    outcome.short = graver(outcome.short, short);
    // What every Container of this run is read against, which does not change
    // between them.
    let reading = Reading {
        store,
        retry: &policy.retry,
        keys,
        destinations,
        listing: &caught.listing,
    };
    // Which Containers are current is what the Journal says rather than what a
    // listing happens to hold (spec: CP-1, OC-1), and the port answers a prefix
    // at a time. One walk under the run's own prefix covers every Container the
    // selection can name — a wanted Entry lies under that prefix by
    // construction — however many mappings overlap it and whichever Containers
    // their Entries turn out to share (spec: PK-8).
    let summaries: BTreeMap<ContainerId, ContainerSummary> = index
        .containers_under(prefix.as_ref())
        .await?
        .into_iter()
        .map(|container| (container.id, container))
        .collect();

    // Said before the first Container is read, so that a caller showing this
    // has a line up while the first — and perhaps largest — object travels.
    let total = wanted_containers.len();
    progress.step(Step::new(Phase::Fetching, 0, total));

    for (done, (container_id, wanted)) in wanted_containers.into_iter().enumerate() {
        let summary = summaries
            .get(&container_id)
            .ok_or(FetchError::ContainerUnreachable { container_id })?;
        let Some(envelope) = container_keys.envelope(container_id)? else {
            // Present but unreadable: the ciphertext stays where it is and the
            // Entries are reported rather than fetched (spec: KL-7, KL-17,
            // RV-2, RV-7).
            outcome.key_lost.push(container_id);
            outcome
                .surfaced
                .extend(wanted.into_iter().map(|target| Surfaced::KeyLost {
                    path: target.location.entry.path,
                    container_id,
                }));
            // A Container nothing can open is one fewer to wait for, so it
            // counts towards the whole the way a fetched one does.
            progress.step(Step::new(Phase::Fetching, done + 1, total));
            continue;
        };

        let placed = container::fetch(&reading, summary, &envelope, &wanted).await?;
        outcome.containers.push(container_id);
        note_refusals(&mut outcome.refused, placed.refused);
        outcome
            .fetched
            .extend(publish_all(index, now, placed.placements).await?);
        progress.step(Step::new(Phase::Fetching, done + 1, total));
    }

    // What this run placed may be the last Entry a held parcel was waiting for
    // (spec: PK-21).
    let_go_parcels(index, &parcels).await?;

    // The Entries came out grouped by Container, and a caller reading a list of
    // paths wants them in the order the Library puts them in (spec: EP-3).
    outcome.fetched.sort_unstable();
    finished(&outcome);
    Ok(outcome)
}

/// Adds the mappings one Container's placing would not touch, once each
/// (spec: EP-13).
///
/// Containers are fetched one after another and several of them may hold Entries
/// under the same refused mapping, so the run keeps the *first* refusal for each
/// mapping: the refusal is a fact about the mapping rather than about the
/// Container that happened to meet it, and reporting one mapping several times
/// would say nothing the first one did not.
///
/// A mapping is its prefix, because that is the key EP-9 bounds — one
/// Library-root mapping and one per top-level component — and the half of the
/// refusal EP-13 asks it to name. The folder is deliberately not the key: two
/// top-level components may be recorded against one folder, and a run that
/// collapsed them would name one mapping and stay silent about the other, so a
/// person who recorded the named one again would walk straight into the one
/// nothing had mentioned.
fn note_refusals(held: &mut Vec<RefusedRoot>, found: Vec<RefusedRoot>) {
    for root in found {
        if !held.iter().any(|seen| seen.prefix == root.prefix) {
            held.push(root);
        }
    }
}

/// The wanted Entries by the Container that holds them, so that each Container
/// is fetched exactly once however many of its Entries are wanted
/// (spec: PK-16).
fn grouped(wanted: Vec<Target>) -> BTreeMap<ContainerId, Vec<Target>> {
    let mut grouped: BTreeMap<ContainerId, Vec<Target>> = BTreeMap::new();
    for target in wanted {
        grouped
            .entry(target.location.container_id)
            .or_default()
            .push(target);
    }
    grouped
}

/// The envelope the committed Keyring maps one Container to, or `None` where it
/// records the key as lost (spec: KL-7).
///
/// A Container the key table says nothing at all about is neither: KL-7 admits
/// exactly two answers at a commit boundary, and reading silence as a key-lost
/// marker would report a loss the Library never recorded.
pub(super) fn envelope(
    key_table: &KeyTable,
    container_id: ContainerId,
) -> FetchResult<Option<KeyEnvelope>> {
    let element = key_table
        .elements()
        .iter()
        .find(|element| element.container_id == container_id)
        .ok_or(FetchError::UnmappedContainer { container_id })?;
    Ok(match element.key {
        ContainerKeyStatus::Envelope(envelope) => Some(envelope),
        ContainerKeyStatus::KeyLost => None,
    })
}

/// Records what the run came to, in counts and Container IDs alone.
fn finished(outcome: &FetchOutcome) {
    info!(
        fetched = outcome.fetched.len(),
        containers = outcome.containers.len(),
        skipped = outcome.skipped,
        // A count and nothing else: a mapping names a prefix and a local root,
        // and neither may reach a diagnostic event.
        mappings = outcome.mappings,
        relocated = outcome
            .relocations
            .iter()
            .filter(|one| matches!(one, Relocation::Relocated { .. }))
            .count(),
        relocations_refused = outcome
            .relocations
            .iter()
            .filter(|one| matches!(one, Relocation::Refused { .. }))
            .count(),
        surfaced = outcome.surfaced.len(),
        refused_roots = outcome.refused.len(),
        key_lost = outcome.key_lost.len(),
        keyring_short = outcome.short.is_some(),
        "a fetch run finished",
    );
}
