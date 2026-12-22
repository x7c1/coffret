//! Replaying the Journal onto the Index from a catch-up's starting point up to
//! the newest head, alongside any other replayer over the same catalog
//! (spec: CK-9).

use coffret_format::decode_journal_record;
use coffret_model::{ControlObjectKind, ControlObjectName, Generation, JournalRecord};
use tracing::debug;

use super::held::Held;
use super::Reading;
use crate::commit::commit_error::{CommitError, CommitResult, ControlObjectFault};
use crate::index::Index;
use crate::index_error::IndexError;

/// Replays the Journal from just after `start` up to the newest head.
///
/// Only the records after the starting point, and every one of them: a gap is a
/// Library this device cannot catch up with rather than one it may commit into
/// (spec: CK-9).
///
/// # Two replayers over one catalog
///
/// This is not the only catch-up that may be running against this Index. The
/// same catalog file is open in every process that holds the Library — a server
/// answering a browser while a `sync` runs in a terminal — and each of them
/// listed the Journal from its own reading of the checkpoint, so two of them
/// arrive at the same records. Nothing in the process prevents that: a lock here
/// would not reach the other process. So the convergence is this loop's, and the
/// checkpoint is what decides it.
///
/// Before each record the loop asks where the catalog stands, and one the
/// checkpoint already covers is stepped over rather than handed to the Index.
/// What that reading cannot cover is the rival that commits in the instant
/// between it and the apply. The Index closes that window itself: it refuses a
/// record at or below the head it stands at with
/// [`IndexError::AlreadyApplied`], inside the same operation and changing
/// nothing (spec: CK-9, RV-5), and that refusal is stepped over too. Every
/// other refusal is reported unchanged — a catalog that genuinely holds two
/// Entries at one path, or a rename no state rule admits, is not a race, and
/// swallowing it would hide the one failure this loop must not hide.
pub(super) async fn replay(
    reading: &Reading<'_>,
    index: &dyn Index,
    start: Option<Generation>,
    newest_head: Option<Generation>,
    mut fetched: Held,
) -> CommitResult<()> {
    let Some(newest_head) = newest_head else {
        return Ok(());
    };
    // The Library's first head is generation 0, so a device starting from
    // nothing replays from there (spec: FM-13).
    let from = match start {
        Some(generation) => generation.next()?.get(),
        None => Generation::FIRST.get(),
    };

    let mut replayed = 0u64;
    let mut stepped_over = 0u64;
    for number in from..=newest_head.get() {
        let generation = Generation::new(number)
            .expect("a number no larger than the newest head is a generation");
        let decoded = match fetched.take(generation) {
            Some(decoded) => decoded,
            None => reading
                .open(&ControlObjectName::head(generation))
                .await?
                .ok_or(CommitError::MissingHead { generation })?,
        };
        match decoded.kind {
            ControlObjectKind::Journal => {
                if covered_by_checkpoint(index, generation).await? {
                    stepped_over += 1;
                    continue;
                }
                let record = decode_journal_record(&decoded.payload, generation)?;
                match replay_record(index, record).await? {
                    Replayed::Applied => replayed += 1,
                    Replayed::AlreadyApplied => stepped_over += 1,
                }
            }
            // The slot this device would have committed into was taken by an
            // epoch activation, and what follows is sealed under a Master Key
            // it does not hold (spec: CP-5).
            ControlObjectKind::ActivationSnapshot => {
                return Err(CommitError::EpochActivated { generation })
            }
            ControlObjectKind::IndexSnapshot
            | ControlObjectKind::Keyring
            | ControlObjectKind::IndexSnapshotPiece => {
                return Err(CommitError::CorruptControlObject {
                    object: ControlObjectName::head(generation),
                    fault: ControlObjectFault::KindNotAdmitted {
                        found: decoded.kind,
                    },
                })
            }
        }
    }

    if replayed > 0 || stepped_over > 0 {
        debug!(
            records = replayed,
            // Never a number a healthy single replay reaches: anything above
            // zero says another replayer was working on this catalog at the
            // same time, which is the one thing a reader of this line cannot
            // infer from anywhere else.
            already_held = stepped_over,
            head = newest_head.get(),
            "replayed the Journal up to the current head",
        );
    }
    Ok(())
}

/// Whether the catalog already stands at or past one record's head.
///
/// The checkpoint is a head generation and a replay is forward-only, so a record
/// at or below it is one the catalog has taken in — from this loop, from another
/// process replaying the same Journal, or from a Snapshot adopted at or after it
/// (spec: CK-9).
async fn covered_by_checkpoint(index: &dyn Index, generation: Generation) -> CommitResult<bool> {
    Ok(index
        .checkpoint()
        .await?
        .is_some_and(|at| generation <= at.head_generation()))
}

/// What replaying one record came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Replayed {
    /// The catalog took it in.
    Applied,
    /// The catalog already stood at or past it, and is left as it was.
    AlreadyApplied,
}

/// Hands one record to the Index, stepping over it where another replayer
/// applied it first.
///
/// [`IndexError::AlreadyApplied`] is the one refusal another replayer accounts
/// for: the Index raises it from its own checkpoint, inside the operation that
/// would otherwise have applied the record, and changes nothing when it does
/// (spec: CK-9, RV-5). Every other refusal says what it says whoever else is
/// running, and is reported.
async fn replay_record(index: &dyn Index, record: JournalRecord) -> CommitResult<Replayed> {
    match index.apply(record).await {
        Ok(()) => Ok(Replayed::Applied),
        Err(IndexError::AlreadyApplied {
            generation,
            checkpoint,
        }) => {
            debug!(
                generation = generation.get(),
                stands_at = checkpoint.get(),
                "stepping over a record another replayer applied first",
            );
            Ok(Replayed::AlreadyApplied)
        }
        Err(refusal) => Err(refusal.into()),
    }
}

#[cfg(test)]
mod tests {
    use coffret_model::{
        CiphertextLenClaim, ContainerAddition, ContainerId, ContainerKind, ContainerSummary,
        ContentHash, DepositedAt, EntryExtent, EntryMetadata, EntryNumber, EntryPath, EntryRename,
        KeyringSegmentChange, MasterKeyEpoch, Mtime,
    };

    use super::*;
    use crate::commit::control_fixtures::commitment;
    use crate::device_state::{DeviceTime, LocalObservation};
    use crate::entry_paths::entry_path;
    use crate::entry_ref::EntryRef;
    use crate::generations::generation;
    use crate::in_memory_index::InMemoryIndex;
    use crate::index_error::RenameRule;

    /// A Library holding one Entry per Container, `inbox/a.jpg` in the first
    /// and `inbox/b.jpg` in the second, at its first head.
    fn two_files() -> JournalRecord {
        let one_file = |seed: u8, text: &str| {
            ContainerAddition::new(
                ContainerSummary {
                    id: ContainerId::from_bytes([seed; ContainerId::BYTE_LEN]),
                    kind: ContainerKind::OneFile,
                    ciphertext_hash: ContentHash::from_bytes([seed; ContentHash::BYTE_LEN]),
                    ciphertext_len: CiphertextLenClaim::new(128).expect("a literal length"),
                    object_ref: None,
                },
                vec![EntryMetadata {
                    path: entry_path(text),
                    captured_path: entry_path(text),
                    extent: EntryExtent::new(0, 10).expect("a literal extent"),
                    mtime: Mtime::from_unix_seconds(1_700_000_000),
                    btime: None,
                    hash: ContentHash::from_bytes([seed; ContentHash::BYTE_LEN]),
                    derived_from: None,
                    mime: None,
                }],
                vec![DepositedAt::from_unix_seconds(1_760_000_000)],
            )
            .expect("a one-file table tiles")
        };
        JournalRecord::new(
            Generation::FIRST,
            None,
            MasterKeyEpoch::FIRST,
            KeyringSegmentChange::new(vec![commitment()], Vec::new())
                .expect("one segment is in generation order"),
            None,
            None,
            vec![one_file(0x21, "inbox/a.jpg"), one_file(0x31, "inbox/b.jpg")],
            Vec::new(),
        )
        .expect("the first head succeeds nothing")
    }

    /// The record at `number` renaming the only Entry of the Container of each
    /// seed in `renames` to the path beside it, in that order.
    fn renaming(number: u64, renames: &[(u8, &str)]) -> JournalRecord {
        JournalRecord::new(
            generation(number),
            Some(generation(number - 1)),
            MasterKeyEpoch::FIRST,
            KeyringSegmentChange::default(),
            None,
            None,
            Vec::new(),
            Vec::new(),
        )
        .and_then(|record| {
            record.with_renames(
                renames
                    .iter()
                    .map(|(seed, to)| {
                        EntryRename::new(
                            ContainerId::from_bytes([*seed; ContainerId::BYTE_LEN]),
                            EntryNumber::FIRST,
                            entry_path(*to),
                        )
                    })
                    .collect::<Result<_, _>>()?,
            )
        })
        .expect("a record renaming Entries in canonical order")
    }

    // CK-9, RV-5, FM-15: two replayers over one catalog, the slower of which
    // read the checkpoint before the faster applied the record it then hands
    // the Index. No state rule refuses either record the second time — the
    // swap would swap its two Entries back, and the rename of an Entry a later
    // record renamed again would carry it back to where it was — so it is the
    // Index's refusal by generation that the slower one steps over, and the
    // catalog and the files waiting to follow their Entries stay where the
    // faster one left them.
    #[tokio::test]
    async fn the_slower_of_two_replayers_steps_over_what_the_faster_applied() {
        let index = InMemoryIndex::new();
        index
            .apply(two_files())
            .await
            .expect("the first head applies");
        for (text, seed) in [("inbox/a.jpg", 0x21), ("inbox/b.jpg", 0x31)] {
            index
                .mark_present(LocalObservation {
                    path: entry_path(text),
                    size: 10,
                    mtime: Mtime::from_unix_seconds(1_700_000_000),
                    at: DeviceTime::from_unix_seconds(1_700_000_500),
                    entry: EntryRef::new(
                        ContainerId::from_bytes([seed; ContainerId::BYTE_LEN]),
                        EntryNumber::FIRST,
                    ),
                    hash: Some(ContentHash::from_bytes([seed; ContentHash::BYTE_LEN])),
                })
                .await
                .expect("recording a materialized file must succeed");
        }
        let swap = renaming(1, &[(0x21, "inbox/b.jpg"), (0x31, "inbox/a.jpg")]);
        let rename = renaming(2, &[(0x21, "albums/a.jpg")]);
        let rename_again = renaming(3, &[(0x21, "albums/z.jpg")]);

        for (raced, ahead) in [
            (swap.clone(), vec![swap]),
            (rename.clone(), vec![rename, rename_again]),
        ] {
            // The slower replayer reads where the catalog stands first ...
            assert!(!covered_by_checkpoint(&index, raced.generation())
                .await
                .expect("reading the checkpoint must succeed"));
            // ... and the faster one replays ahead of it before it gets on.
            for record in ahead {
                assert_eq!(
                    replay_record(&index, record)
                        .await
                        .expect("the faster replayer applies each record"),
                    Replayed::Applied,
                );
            }
            let stood_at = index
                .snapshot()
                .await
                .expect("an applied catalog has a state to checkpoint");
            let waited_for = waiting(&index).await;

            assert_eq!(
                replay_record(&index, raced)
                    .await
                    .expect("a record another replayer applied first is not a failure"),
                Replayed::AlreadyApplied,
            );
            assert_eq!(
                index
                    .snapshot()
                    .await
                    .expect("an applied catalog has a state to checkpoint"),
                stood_at,
                "the slower replay does not carry the catalog back",
            );
            assert_eq!(waiting(&index).await, waited_for);
        }
        assert_eq!(
            waiting(&index).await,
            [
                Some(entry_path("albums/z.jpg")),
                Some(entry_path("inbox/a.jpg"))
            ],
            "each file waits for where its Entry stands now",
        );
    }

    /// Where the files at `inbox/a.jpg` and `inbox/b.jpg` wait to follow
    /// their Entries to.
    async fn waiting(index: &InMemoryIndex) -> [Option<EntryPath>; 2] {
        let mut waiting = [None, None];
        for (slot, text) in waiting.iter_mut().zip(["inbox/a.jpg", "inbox/b.jpg"]) {
            *slot = index
                .local_entry_at(&entry_path(text))
                .await
                .expect("reading a local file's row must succeed")
                .expect("this device keeps a row for each file")
                .relocate_to;
        }
        waiting
    }

    // CK-9, FM-15: a rename the catalog refuses by a state rule is not one
    // somebody else applied — it is reported as it stands.
    #[tokio::test]
    async fn a_refused_rename_is_reported_as_it_stands() {
        let index = InMemoryIndex::new();
        index
            .apply(two_files())
            .await
            .expect("the first head applies");

        match replay_record(&index, renaming(1, &[(0x21, "inbox/a.jpg")])).await {
            Err(CommitError::Index(IndexError::RenameRefused {
                element: 0,
                rule: RenameRule::PathUnchanged,
            })) => {}
            other => panic!("expected the refusal to be reported as it stands, got {other:?}"),
        }
    }
}
