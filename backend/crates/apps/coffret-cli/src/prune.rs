//! Removing the Journal records the Snapshot of the Library's head covers, the
//! Keyring generations older than the one it records, the older checkpoints,
//! and the pieces it does not list.

use coffret_device::{run_prune, PruneOutcome, Redacted};

use crate::answer::{Answer, Form, Pruned, Ran};
use crate::library_args::LibraryArgs;
use crate::report::{self, Report};
use coffret_shell::passphrase;

pub async fn run(args: LibraryArgs, form: Form) -> anyhow::Result<Ran> {
    let outcome = run_prune(&args.library(), passphrase::entering(args.passphrase_stdin)).await?;

    report::summary(&said(&outcome), form);
    // A record, a Keyring replica, an older checkpoint or a piece left in
    // place is work for a later run, which is what the findings status says:
    // the run did what it could, and a script that only asked whether the
    // command failed must not read it as the whole job.
    let report = match outcome.left_work() {
        true => Report::Findings,
        false => Report::Clean,
    };
    Ok(Ran {
        report,
        answer: Answer::Pruned(Pruned::from(&outcome)),
        findings: Vec::new(),
    })
}

/// The summary line, and one line under it per record, Keyring replica, older
/// checkpoint or piece left in place.
///
/// Generations rather than object names for records, the control object name
/// of anything else, and the reason in its redacted form: what a person needs
/// is which object and what Storage said, and nothing in any of them is a name
/// of theirs.
fn said(outcome: &PruneOutcome) -> Vec<String> {
    let snapshot = match outcome.wrote_snapshot {
        true => format!("wrote checkpoint {}", outcome.snapshot),
        false => format!("checkpoint {} was already there", outcome.snapshot),
    };
    let removed = match outcome.removed_range() {
        Some((oldest, newest)) if oldest == newest => {
            format!("removed 1 Journal record (head {oldest})")
        }
        Some((oldest, newest)) => format!(
            "removed {} Journal records (heads {oldest} to {newest})",
            outcome.removed.len()
        ),
        None => "removed no Journal record".to_owned(),
    };
    let replicas = counted(
        outcome.removed_replicas.len(),
        "superseded Keyring replica",
        "superseded Keyring replicas",
    );
    let snapshots = counted(
        outcome.removed_snapshots.len(),
        "older checkpoint",
        "older checkpoints",
    );
    let pieces = counted(
        outcome.removed_pieces.len(),
        "unused piece",
        "unused pieces",
    );
    let mut lines = vec![format!(
        "{snapshot}, {removed}, kept head {}, trashed {replicas}, trashed {snapshots} and {pieces}",
        outcome.head
    )];
    lines.extend(outcome.unremoved.iter().map(|unremoved| {
        format!(
            "head {} was not removed ({}); the next prune removes it",
            unremoved.generation,
            unremoved.cause.redacted()
        )
    }));
    lines.extend(outcome.unremoved_replicas.iter().map(|unremoved| {
        format!(
            "Keyring replica {} was not trashed ({}); the next prune trashes it",
            unremoved.replica,
            unremoved.cause.redacted()
        )
    }));
    lines.extend(
        outcome
            .unremoved_snapshots
            .iter()
            .map(|unremoved| ("checkpoint", unremoved))
            .chain(
                outcome
                    .unremoved_pieces
                    .iter()
                    .map(|unremoved| ("piece", unremoved)),
            )
            .map(|(what, unremoved)| {
                format!(
                    "{what} {} was not trashed ({}); the next prune trashes it",
                    unremoved.object,
                    unremoved.cause.redacted()
                )
            }),
    );
    lines
}

/// `count` of a thing, `no` where it is none.
fn counted(count: usize, one: &str, many: &str) -> String {
    match count {
        0 => format!("no {one}"),
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

#[cfg(test)]
mod tests {
    use coffret_device::{
        CommitError, ControlObjectName, Generation, StorageError, UnremovedRecord,
        UnremovedReplica, UnremovedSnapshotObject,
    };

    use super::*;

    fn generation(number: u64) -> Generation {
        Generation::new(number).expect("a small generation is one")
    }

    fn refusal() -> CommitError {
        CommitError::Storage(StorageError::Rejected {
            status: 503,
            detail: "the provider's own words".to_owned(),
            source: None,
        })
    }

    fn piece(number: u64, digit: char) -> ControlObjectName {
        ControlObjectName::parse(&format!(
            "piece-{number}-{}.cfrt",
            digit.to_string().repeat(64)
        ))
        .expect("a piece's name parses")
    }

    fn replica(number: u64, position: u16) -> ControlObjectName {
        ControlObjectName::parse(&format!("key-{number}-ab12-r{position}-of-3.cfrt"))
            .expect("a replica's name parses")
    }

    // The summary says the checkpoint, the range removed, the head kept, the
    // Keyring replicas, older checkpoints and pieces trashed, and a record, a
    // replica, a checkpoint or a piece left in place gets a line of its own
    // with Storage's answer in its redacted form.
    #[test]
    fn the_summary_says_the_range_and_each_record_left_in_place() {
        let outcome = PruneOutcome {
            head: generation(9),
            snapshot: ControlObjectName::index_snapshot(generation(9)),
            wrote_snapshot: true,
            covered_through: generation(9),
            removed: (0..=7).filter(|n| *n != 4).map(generation).collect(),
            already_gone: Vec::new(),
            kept: Vec::new(),
            unremoved: vec![UnremovedRecord {
                generation: generation(4),
                cause: refusal(),
            }],
            removed_replicas: vec![replica(7, 0), replica(7, 1)],
            unremoved_replicas: vec![UnremovedReplica {
                replica: replica(7, 2),
                cause: refusal(),
            }],
            removed_snapshots: vec![ControlObjectName::index_snapshot(generation(3))],
            unremoved_snapshots: vec![UnremovedSnapshotObject {
                object: ControlObjectName::index_snapshot(generation(6)),
                cause: refusal(),
            }],
            removed_pieces: vec![piece(3, 'a'), piece(6, 'b')],
            unremoved_pieces: vec![UnremovedSnapshotObject {
                object: piece(6, 'c'),
                cause: refusal(),
            }],
        };

        let lines = said(&outcome);

        assert_eq!(
            lines[0],
            "wrote checkpoint idx-9.cfrt, removed 7 Journal records (heads 0 to 7), kept head 9, \
             trashed 2 superseded Keyring replicas, trashed 1 older checkpoint and 2 unused pieces",
        );
        assert_eq!(lines.len(), 5, "{lines:?}");
        assert!(
            lines[1].starts_with("head 4 was not removed ("),
            "{lines:?}"
        );
        assert!(
            lines[1].ends_with("; the next prune removes it"),
            "{lines:?}"
        );
        assert!(!lines[1].contains("the provider's own words"), "{lines:?}");
        assert!(
            lines[2].starts_with("Keyring replica key-7-ab12-r2-of-3.cfrt was not trashed ("),
            "{lines:?}"
        );
        assert!(
            lines[2].ends_with("; the next prune trashes it"),
            "{lines:?}"
        );
        assert!(!lines[2].contains("the provider's own words"), "{lines:?}");
        assert!(
            lines[3].starts_with("checkpoint idx-6.cfrt was not trashed ("),
            "{lines:?}"
        );
        assert!(
            lines[4].starts_with(&format!("piece {} was not trashed (", piece(6, 'c'))),
            "{lines:?}"
        );
        assert!(
            lines[4].ends_with("; the next prune trashes it"),
            "{lines:?}"
        );
    }

    // One trashed replica is said in the singular, and none is said too, as
    // are the older checkpoints and the pieces.
    #[test]
    fn the_summary_counts_the_trashed_replicas() {
        let mut outcome = PruneOutcome {
            head: generation(2),
            snapshot: ControlObjectName::index_snapshot(generation(2)),
            wrote_snapshot: false,
            covered_through: generation(2),
            removed: Vec::new(),
            already_gone: Vec::new(),
            kept: Vec::new(),
            unremoved: Vec::new(),
            removed_replicas: Vec::new(),
            unremoved_replicas: Vec::new(),
            removed_snapshots: Vec::new(),
            unremoved_snapshots: Vec::new(),
            removed_pieces: Vec::new(),
            unremoved_pieces: Vec::new(),
        };
        assert_eq!(
            said(&outcome),
            [
                "checkpoint idx-2.cfrt was already there, removed no Journal record, kept head 2, \
              trashed no superseded Keyring replica, trashed no older checkpoint and no unused \
              piece"
            ],
        );

        outcome.removed_replicas.push(replica(1, 0));
        assert!(
            said(&outcome)[0].contains(", trashed 1 superseded Keyring replica,"),
            "{:?}",
            said(&outcome),
        );
    }
}
