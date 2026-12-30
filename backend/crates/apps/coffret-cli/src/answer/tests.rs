//! The golden answers: the whole object a run prints under `--json`, for
//! outcomes and failures assembled by hand.
//!
//! What the built binary answers is pinned in `tests/json.rs` for every
//! command, against a bucket that holds nothing. These are the answers that
//! need a Library with something in it — counts that are not zero, findings,
//! and the refusals a script branches on — which a unit case can assemble and
//! an ordinary test run cannot reach on real Storage.

use std::path::Path;

use serde_json::{json, Value};

use coffret_device::{
    CommitError, ContainerId, EntryFetch, EntryFetchOutcome, EntryNumber, EntryPath, EntryRef,
    Error, FetchError, FetchOutcome, FileAndFolder, Finding, FindingReason, Findings, FormatError,
    FreezeOutcome, IndexError, LocalIoError, LocalOperation, PendingChange, ProviderSettings,
    PruneError, PruneRefusal, RebaseRule, RenameError, RenameRefusal, RenamedPath, ShortKeyring,
    StorageError, SyncError, SyncOutcome,
};

use super::*;
use crate::refusal::Refusal;

/// The log file every answer here names.
const LOG: &str = "/state/logs/coffret-20260101T000000Z-000.log";

/// `document` as the JSON it prints.
fn printed(document: &Document<'_>) -> Value {
    serde_json::from_str(&document.rendered()).expect("the answer is JSON")
}

/// What a run of `command` that succeeded with `ran` prints.
fn succeeded(command: &'static str, ran: &Ran) -> Value {
    printed(&Document::succeeded(command, Some(Path::new(LOG)), ran))
}

/// What a run of `command` that failed with `error` prints.
fn failed(command: &'static str, error: impl Into<anyhow::Error>) -> Value {
    let error = error.into();
    printed(&Document::failed(
        Some(command),
        Some(Path::new(LOG)),
        Failure::of(&error),
        &Findings::repaired_before(error.as_ref()),
    ))
}

fn path(literal: &str) -> EntryPath {
    EntryPath::parse(literal).expect("the literal is an Entry Path")
}

fn container(seed: u8) -> ContainerId {
    ContainerId::from_bytes([seed; ContainerId::BYTE_LEN])
}

/// A file this device had and is gone from disk, as a sync surfaces it.
fn deleted(literal: &str) -> Finding {
    Finding::Surfaced {
        path: path(literal),
        reason: FindingReason::DeletedLocally,
    }
}

/// A file deleted from the Library whose unedited copy here was discarded into
/// the trash, as a sync settles it.
fn discarded(literal: &str) -> Finding {
    Finding::Surfaced {
        path: path(literal),
        reason: FindingReason::Discarded,
    }
}

// A sync that carried files and surfaced one: the counts, the head it did not
// commit, and the finding by its path and reason beside the line the text form
// prints for it — and the exit status that finding turns.
#[test]
fn a_sync_answers_its_counts_and_its_findings() {
    let outcome = SyncOutcome {
        reserved: Vec::new(),
        relocations: Vec::new(),
        added: vec![container(1), container(2)],
        replaced: vec![container(3)],
        renamed: Vec::new(),
        unchanged: 4,
        mappings: 1,
        surfaced: Vec::new(),
        unavailable: Vec::new(),
        settled: Vec::new(),
        commit: None,
        retained_keyrings: Vec::new(),
    };
    let findings = Findings::assembled([deleted("albums/a.jpg"), discarded("albums/b.jpg")]);
    let ran = Ran::found(
        crate::report::findings(&findings, Form::Json),
        Answer::Synced(Synced::from(&outcome)),
        &findings,
    );

    assert_eq!(
        succeeded("sync", &ran),
        json!({
            "version": 1,
            "command": "sync",
            "exit_status": 2,
            "log": LOG,
            "answer": {
                "added": 2,
                "replaced": 1,
                "renamed": 0,
                "unchanged": 4,
                "committed_head": null,
                "mappings": 1,
            },
            "error": null,
            "findings": [{
                "kind": "surfaced",
                "needs_attention": true,
                "said": "surfaced albums/a.jpg: this device had it and it is gone from disk",
                "path": "albums/a.jpg",
                "reason": "DeletedLocally",
            }, {
                // Said as what was done, under a kind word of its own, so a
                // script splitting `said` finds one on every finding.
                "kind": "surfaced",
                "needs_attention": false,
                "said": "discarded albums/b.jpg: it was deleted from the Library, and \
                         this device's unedited copy was discarded into the trash",
                "path": "albums/b.jpg",
                "reason": "Discarded",
            }],
        }),
    );
}

// OC-4: Keyring replicas no head names are a finding of their own kind, with
// the generation and the count, and nobody has to act on them.
#[test]
fn a_sync_answers_the_keyring_replicas_it_retained() {
    let outcome = SyncOutcome {
        reserved: Vec::new(),
        relocations: Vec::new(),
        added: Vec::new(),
        replaced: Vec::new(),
        renamed: Vec::new(),
        unchanged: 0,
        mappings: 1,
        surfaced: Vec::new(),
        unavailable: Vec::new(),
        settled: Vec::new(),
        commit: None,
        retained_keyrings: vec![coffret_device::RetainedKeyringReplicas {
            generation: coffret_device::Generation::new(2).expect("a small generation is one"),
            replicas: 3,
        }],
    };
    let findings = Findings::from(&outcome);
    let ran = Ran::found(
        crate::report::findings(&findings, Form::Json),
        Answer::Synced(Synced::from(&outcome)),
        &findings,
    );

    let answered = succeeded("sync", &ran);
    assert_eq!(answered["exit_status"], 0, "{answered}");
    assert_eq!(
        answered["findings"],
        json!([{
            "kind": "retained_keyring",
            "needs_attention": false,
            "said": "retained Keyring generation 2: 3 replicas that no head names, left by \
                     an interrupted commit most likely — kept, and nothing reads them",
            "generation": 2,
            "replicas": 3,
        }]),
    );
}

// A sync that carried a file renamed on disk as a rename of its Entry: the
// count in the answer, and the rename said once more as a finding from the old
// path to the new one, which nobody has to act on. A pair whose rename was
// refused is said too, under its own reason, beside the deletion it fell back
// to (spec: EP-10).
#[test]
fn a_sync_answers_the_renames_it_detected() {
    let outcome = SyncOutcome {
        reserved: Vec::new(),
        relocations: Vec::new(),
        added: vec![container(1)],
        replaced: Vec::new(),
        renamed: vec![RenamedPath {
            from: path("inbox/a.jpg"),
            to: path("albums/a.jpg"),
        }],
        unchanged: 2,
        mappings: 1,
        surfaced: Vec::new(),
        unavailable: Vec::new(),
        settled: Vec::new(),
        commit: None,
        retained_keyrings: Vec::new(),
    };
    // Assembled as the device layer makes them out of the outcome: the rename
    // first, then what the scan surfaced.
    let findings = Findings::assembled([
        Finding::Surfaced {
            path: path("albums/a.jpg"),
            reason: FindingReason::Renamed {
                from: path("inbox/a.jpg"),
            },
        },
        Finding::Surfaced {
            path: path("x/y.jpg"),
            reason: FindingReason::RenameRefused {
                from: path("b.jpg"),
                refusal: RenameRefusal::FileAndFolder { path: path("x") },
            },
        },
        deleted("b.jpg"),
    ]);
    let ran = Ran::found(
        crate::report::findings(&findings, Form::Json),
        Answer::Synced(Synced::from(&outcome)),
        &findings,
    );

    assert_eq!(
        succeeded("sync", &ran),
        json!({
            "version": 1,
            "command": "sync",
            "exit_status": 2,
            "log": LOG,
            "answer": {
                "added": 1,
                "replaced": 0,
                "renamed": 1,
                "unchanged": 2,
                "committed_head": null,
                "mappings": 1,
            },
            "error": null,
            "findings": [{
                "kind": "surfaced",
                "needs_attention": false,
                "said": "renamed inbox/a.jpg → albums/a.jpg: this device's file of inbox/a.jpg \
                         was renamed here, and its Entry was renamed to follow it without \
                         uploading anything",
                "path": "albums/a.jpg",
                "reason": "Renamed",
            }, {
                "kind": "surfaced",
                "needs_attention": true,
                "said": "surfaced x/y.jpg: it holds what this device's file of b.jpg held \
                         before that file went, and renaming that Entry here was refused (the \
                         rename would make \"x\" both a file and a folder); it is taken as a new \
                         file instead",
                "path": "x/y.jpg",
                "reason": "RenameRefused",
            }, {
                "kind": "surfaced",
                "needs_attention": true,
                "said": "surfaced b.jpg: this device had it and it is gone from disk",
                "path": "b.jpg",
                "reason": "DeletedLocally",
            }],
        }),
    );
}

// A file a sync left out for making a path both a file and a
// folder is said with what helps (spec: EP-6). Where the folder is the one a
// top-level mapping of this device is mapped at, renaming it on disk changes
// nothing (spec: EP-9), so the answer says which folder it is and never offers
// that; beside any other folder it offers renaming either.
#[test]
fn a_file_left_out_beside_a_mapped_folder_is_not_told_to_rename_the_folder() {
    let said = |mapped| {
        let findings = Findings::assembled([Finding::Surfaced {
            path: path("notes/x.pdf"),
            reason: FindingReason::FileAndFolder {
                both: path("notes"),
                mapped,
                froze_nothing: false,
            },
        }]);
        let ran = Ran::found(
            crate::report::findings(&findings, Form::Json),
            Answer::Synced(Synced::from(&SyncOutcome {
                reserved: Vec::new(),
                relocations: Vec::new(),
                added: Vec::new(),
                replaced: Vec::new(),
                renamed: Vec::new(),
                unchanged: 0,
                mappings: 2,
                surfaced: Vec::new(),
                unavailable: Vec::new(),
                settled: Vec::new(),
                commit: None,
                retained_keyrings: Vec::new(),
            })),
            &findings,
        );
        let answered = succeeded("sync", &ran);
        assert_eq!(answered["findings"][0]["reason"], "FileAndFolder");
        assert_eq!(answered["findings"][0]["needs_attention"], true);
        answered["findings"][0]["said"]
            .as_str()
            .expect("a finding is said as a string")
            .to_owned()
    };

    let mapped = said(true);
    assert_eq!(
        mapped,
        "surfaced notes/x.pdf: it was left out, because adding it would make \"notes\" both a \
         file and a folder, and the folder is the one this device maps at \"notes\", so \
         renaming that folder on disk changes nothing; rename the file \"notes\", then run again",
    );
    for never in ["rename the file or the folder", "another name"] {
        assert!(
            !mapped.contains(never),
            "neither renaming the mapped folder nor mapping it elsewhere is offered: {mapped}",
        );
    }
    assert_eq!(
        said(false),
        "surfaced notes/x.pdf: it was left out, because adding it would make \"notes\" both a \
         file and a folder; rename the file or the folder, then run again",
    );
}

// A freeze any file of which would make a path both a file and a folder packs
// nothing (spec: EP-6): its answer counts the files that stood in the way, and
// each one's finding says that nothing was frozen, the path quoted, and what to
// rename before freezing again. Beside a folder a top-level mapping of this
// device is mapped at, that is the file (spec: EP-9).
#[test]
fn a_refused_freeze_answers_with_the_files_in_the_way() {
    let outcome = FreezeOutcome {
        packs: Vec::new(),
        absorbed: Vec::new(),
        packed_already: 0,
        mappings: 2,
        surfaced: Vec::new(),
        file_and_folder: vec![FileAndFolder {
            path: path("notes/x.pdf"),
            both: path("notes"),
            mapped: true,
        }],
        unavailable: Vec::new(),
        settled: Vec::new(),
        released: 0,
        lapsed: Vec::new(),
        commit: None,
        short: None,
    };
    let findings = Findings::from(&outcome);
    let ran = Ran::found(
        crate::report::findings(&findings, Form::Json),
        Answer::Frozen(Frozen::from(&outcome)),
        &findings,
    );

    assert_eq!(
        succeeded("freeze", &ran),
        json!({
            "version": 1,
            "command": "freeze",
            "exit_status": 2,
            "log": LOG,
            "answer": {
                "packs": 0,
                "entries": 0,
                "absorbed": 0,
                "packed_already": 0,
                "committed_head": null,
                "mappings": 2,
                "file_and_folder": 1,
            },
            "error": null,
            "findings": [{
                "kind": "surfaced",
                "needs_attention": true,
                "said": "surfaced notes/x.pdf: nothing was frozen, because adding it would make \
                         \"notes\" both a file and a folder, and the folder is the one this \
                         device maps at \"notes\", so renaming that folder on disk changes \
                         nothing; rename the file \"notes\", then freeze again",
                "path": "notes/x.pdf",
                "reason": "FileAndFolder",
            }],
        }),
    );
}

#[test]
fn a_fetch_answers_its_counts() {
    let outcome = FetchOutcome {
        relocations: Vec::new(),
        fetched: vec![path("albums/a.jpg"), path("albums/b.jpg")],
        containers: vec![container(1)],
        skipped: 3,
        mappings: 2,
        surfaced: Vec::new(),
        refused: Vec::new(),
        key_lost: Vec::new(),
        short: None,
    };
    let ran = Ran::clean(Answer::Fetched(Fetched::from(&outcome)));

    assert_eq!(
        succeeded("fetch", &ran),
        json!({
            "version": 1,
            "command": "fetch",
            "exit_status": 0,
            "log": LOG,
            "answer": { "fetched": 2, "containers": 1, "skipped": 3, "mappings": 2 },
            "error": null,
            "findings": [],
        }),
    );
}

// A Container whose key the Library no longer holds is key-lost, not locked:
// a Library without its Master Key is the error `master_key_not_unlocked`, not
// a finding. The kind and the line say the state it is (spec: KL-7, RV-7).
#[test]
fn a_key_lost_container_is_found_by_that_name() {
    let container_id = container(9);
    let outcome = FetchOutcome {
        relocations: Vec::new(),
        fetched: Vec::new(),
        containers: Vec::new(),
        skipped: 0,
        mappings: 1,
        surfaced: Vec::new(),
        refused: Vec::new(),
        key_lost: vec![container_id],
        short: None,
    };
    let findings = Findings::assembled([Finding::KeyLostContainer { container_id }]);
    let ran = Ran::found(
        crate::report::findings(&findings, Form::Json),
        Answer::Fetched(Fetched::from(&outcome)),
        &findings,
    );

    let answered = succeeded("fetch", &ran);
    assert_eq!(
        answered["findings"],
        json!([{
            "kind": "key_lost_container",
            "needs_attention": true,
            "said": format!("key-lost container {container_id}"),
            "container_id": container_id.to_string(),
        }]),
        "{answered}",
    );
}

// The one-Entry form's answers, the counts the text form prints for each of
// them, and how many files came with the Entry out of the parcels it read
// (spec: PK-16).
#[test]
fn a_fetch_of_one_entry_answers_which_of_its_answers_it_is() {
    let answered = |outcome: &EntryFetchOutcome| {
        serde_json::to_value(FetchedEntry::from(outcome)).expect("the answer is JSON")
    };
    assert_eq!(
        answered(&EntryFetchOutcome {
            alongside: vec![path("books/vol-1/002.jpg"), path("books/vol-1/003.jpg"),],
            ..EntryFetchOutcome::of(EntryFetch::Placed)
        }),
        json!({ "entry": "placed", "fetched": 1, "skipped": 0, "alongside": 2 }),
    );
    assert_eq!(
        answered(&EntryFetchOutcome::of(EntryFetch::AlreadyPresent)),
        json!({ "entry": "already_present", "fetched": 0, "skipped": 1, "alongside": 0 }),
    );
}

// The refusal the dead-grant checks branch on: a Drive Library with no grant,
// its kind the device error's variant, and the sentence that names the command
// to run.
#[test]
fn a_library_with_no_grant_answers_not_authorized() {
    let error = Error::NotAuthorized {
        library: coffret_device::LibraryRef::named("main"),
        cause: None,
    };

    assert_eq!(
        failed("sync", error),
        json!({
            "version": 1,
            "command": "sync",
            "exit_status": 1,
            "log": LOG,
            "answer": null,
            "error": {
                "kind": "not_authorized",
                "message": "the Library \"main\" has no usable grant on Google Drive; run \
                            `coffret authorize --library main`",
                "advice": [],
            },
            "findings": [],
        }),
    );
}

// The other way a grant dies: a refresh token the provider will not take, which
// arrives inside a flow as Storage having rejected the credentials.
#[test]
fn credentials_storage_rejected_answer_unauthenticated_whichever_flow_met_them() {
    let error = Error::from(SyncError::Storage(StorageError::Unauthenticated {
        detail: "the token has expired".to_owned(),
        source: None,
    }));

    let answered = failed("sync", error);
    assert_eq!(answered["error"]["kind"], "unauthenticated", "{answered}");
}

// Storage not coming through is `storage` under a flow, as the explorer's
// server names it, rather than the flow's own name.
#[test]
fn storage_not_answering_under_a_flow_answers_storage() {
    let error = Error::from(SyncError::Storage(StorageError::Timeout {
        detail: "no answer".to_owned(),
        source: None,
    }));

    let answered = failed("sync", error);
    assert_eq!(answered["error"]["kind"], "storage", "{answered}");
}

// An Index file older than this build carries forward, refused inside a sync:
// the kind, and the two layouts as numbers rather than inside the sentence.
#[test]
fn an_index_at_an_older_layout_answers_unsupported_schema_with_both_versions() {
    let error = Error::from(SyncError::Index(IndexError::UnsupportedSchema {
        found: 3,
        supported: 5,
    }));
    let message = format!(
        "{:#}",
        anyhow::Error::from(Error::from(SyncError::Index(
            IndexError::UnsupportedSchema {
                found: 3,
                supported: 5,
            },
        )))
    );

    assert_eq!(
        failed("sync", error),
        json!({
            "version": 1,
            "command": "sync",
            "exit_status": 1,
            "log": LOG,
            "answer": null,
            "error": {
                "kind": "unsupported_schema",
                "message": message,
                "advice": [],
                "found": 3,
                "supported": 5,
            },
            "findings": [],
        }),
    );
    assert!(message.contains("schema version 3"), "{message}");
}

// A listing that read its mappings out of a refused file answers them, and
// says why the Index was not opened in the same shape a failure has.
#[test]
fn a_listing_of_a_refused_file_answers_the_refusal_beside_the_mappings() {
    let refusal = IndexError::UnsupportedSchema {
        found: 1,
        supported: 5,
    };
    let answered = serde_json::to_value(Mappings::new(&[], Some(Failure::of_index(&refusal))))
        .expect("the answer is JSON");

    assert_eq!(
        answered,
        json!({
            "mappings": [],
            "refused": {
                "kind": "unsupported_schema",
                "message": refusal.to_string(),
                "advice": [],
                "found": 1,
                "supported": 5,
            },
        }),
    );
}

// A mapped folder on a filesystem that gives no file lock: the line names the
// folder, says the filesystem gives no lock, and says where the folder has to
// be, which is the one thing a person can change about it.
#[test]
fn a_lock_the_filesystem_cannot_give_says_the_folder_must_be_on_a_local_disk() {
    let refusal = || {
        Error::Local(LocalIoError::new(
            LocalOperation::Locking,
            "/mnt/share/albums",
            std::io::Error::from(std::io::ErrorKind::Unsupported),
        ))
    };
    let said = crate::report::failed(&anyhow::Error::from(refusal())).said;

    let answered = failed("add", refusal());
    assert_eq!(answered["error"]["kind"], "local", "{answered}");
    assert_eq!(answered["error"]["message"], said[0], "{answered}");
    assert!(
        said[0].starts_with(
            "/mnt/share/albums could not be locked — its filesystem provides no file lock, and \
             it has to be on a local disk"
        ),
        "{said:?}"
    );
}

// A one-Entry fetch no mapping reaches: `unmapped`, the reason the explorer's
// server gives the same refusal, with the sentence and the next step exactly as
// the text form prints them.
#[test]
fn an_entry_no_mapping_reaches_answers_unmapped() {
    let error = crate::fetch::next_step(Error::Fetch {
        cause: Box::new(FetchError::UnmappedEntryPath {
            path: path("albums/a.jpg"),
        }),
    });
    let said = crate::report::failed(&error).said;

    let answered = failed("fetch", error);
    assert_eq!(answered["error"]["kind"], "unmapped", "{answered}");
    assert_eq!(answered["error"]["message"], said[0], "{answered}");
    assert!(
        said[0].ends_with("run this again"),
        "the next step is part of the sentence: {said:?}"
    );
}

// A rename that committed: how many Entries, whether a folder, and the head —
// and a finding about this device's files beside them, which turns the exit
// status as it does for a sync.
#[test]
fn a_rename_answers_what_it_renamed_and_the_head() {
    let findings = Findings::assembled([deleted("albums/front.jpg")]);
    let ran = Ran::found(
        crate::report::Report::Findings,
        Answer::Renamed(Renamed::assembled(3, true, 7)),
        &findings,
    );

    let answered = succeeded("rename", &ran);
    assert_eq!(answered["command"], "rename");
    assert_eq!(answered["exit_status"], 2);
    assert_eq!(
        answered["answer"],
        json!({ "renamed": 3, "folder": true, "committed_head": 7 }),
    );
    assert_eq!(answered["findings"][0]["kind"], "surfaced", "{answered}");
    assert_eq!(answered["error"], Value::Null);
}

// A prune that removed a stretch of records and could not remove one, and
// trashed superseded Keyring replicas but one: the head kept, the checkpoint
// it rested on, the range, the replicas trashed — and the record and the
// replica left in place, which are work for a later run and turn the exit
// status.
#[test]
fn a_prune_answers_what_it_removed_and_what_it_left() {
    let ran = Ran {
        report: crate::report::Report::Findings,
        answer: Answer::Pruned(Pruned::assembled(
            9,
            true,
            0..=7,
            vec![8],
            5,
            vec!["key-8-ab12-r2-of-3.cfrt".to_owned()],
        )),
        findings: Vec::new(),
    };

    let answered = succeeded("prune", &ran);
    assert_eq!(answered["command"], "prune");
    assert_eq!(answered["exit_status"], 2);
    assert_eq!(
        answered["answer"],
        json!({
            "head": 9,
            "snapshot": "idx-9.cfrt",
            "wrote_snapshot": true,
            "removed": 8,
            "oldest_removed": 0,
            "newest_removed": 7,
            "unremoved": [8],
            "removed_replicas": 5,
            "unremoved_replicas": ["key-8-ab12-r2-of-3.cfrt"],
            "removed_snapshots": 0,
            "unremoved_snapshots": [],
            "removed_pieces": 0,
            "unremoved_pieces": [],
        }),
    );
    assert_eq!(answered["error"], Value::Null);
}

// Each refusal of a prune is named by its own kind, with the sentence the text
// form prints, and none of them is mistaken for the flow failing.
#[test]
fn each_prune_refusal_answers_its_own_kind() {
    let snapshot = coffret_device::ControlObjectName::index_snapshot(
        coffret_device::Generation::new(5).expect("a small generation is one"),
    );
    let generation = coffret_device::Generation::new(3).expect("a small generation is one");
    for (refusal, kind, said) in [
        (
            PruneRefusal::NothingCommitted,
            "nothing_committed",
            "the Library has committed nothing",
        ),
        (
            PruneRefusal::KeyringIncomplete {
                snapshot: snapshot.clone(),
                short: ShortKeyring::new(generation, 3, 1, 0),
            },
            "keyring_incomplete",
            "is missing 1 of its 3 replicas",
        ),
        (
            PruneRefusal::KeyringIncomplete {
                snapshot: snapshot.clone(),
                short: ShortKeyring::new(generation, 3, 0, 2),
            },
            "keyring_incomplete",
            "Storage did not hand over 2 of the 3 replicas",
        ),
        (
            PruneRefusal::PiecesUnusable {
                snapshot: snapshot.clone(),
                missing: vec![coffret_device::ControlObjectName::parse(&format!(
                    "piece-4-{}.cfrt",
                    "a".repeat(64)
                ))
                .expect("a piece's name parses")],
                mismatching: Vec::new(),
                disagreeing: None,
            },
            "pieces_unusable",
            "lists pieces Storage does not hold (piece-4-",
        ),
    ] {
        let answered = failed("prune", Error::from(PruneError::from(refusal)));
        assert_eq!(answered["error"]["kind"], kind, "{answered}");
        assert_eq!(answered["exit_status"], 1);
        let message = answered["error"]["message"]
            .as_str()
            .expect("a message is a string");
        assert!(
            message.starts_with("the prune did not finish: the prune was refused: "),
            "{message}"
        );
        assert!(message.contains(said), "{message}");
    }
}

// A repack that rewrote some Packs and kept one: the counts, the bytes sent
// and the head it committed.
#[test]
fn a_repack_answers_its_counts_and_the_bytes_it_sent() {
    let ran = Ran {
        report: crate::report::Report::Clean,
        answer: Answer::Repacked(Repacked::assembled(3, 1, 2, 2, 4_096, Some(12))),
        findings: Vec::new(),
    };

    let answered = succeeded("repack", &ran);
    assert_eq!(answered["command"], "repack");
    assert_eq!(answered["exit_status"], 0);
    assert_eq!(
        answered["answer"],
        json!({
            "selected": 3,
            "kept": 1,
            "removed": 2,
            "added": 2,
            "uploaded": 4096,
            "committed_head": 12,
        }),
    );
    assert_eq!(answered["error"], Value::Null);
}

// A repack refused because a Pack it had to rewrite could not be read is named
// by why, and says which Pack and that nothing was repacked (spec: PK-23).
#[test]
fn each_repack_refusal_answers_its_own_kind() {
    for (reason, kind, said) in [
        (
            coffret_device::PackRefusal::KeyLost,
            "pack_key_lost",
            "records its key as lost",
        ),
        (
            coffret_device::PackRefusal::Unverified(coffret_device::Unverified::Disagrees),
            "pack_unverified",
            "could not be read and verified",
        ),
    ] {
        let error = Error::from(coffret_device::RepackError::from(
            coffret_device::RepackRefusal {
                container_id: container(7),
                reason,
            },
        ));
        let answered = failed("repack", error);
        assert_eq!(answered["error"]["kind"], kind, "{answered}");
        assert_eq!(answered["exit_status"], 1);
        let message = answered["error"]["message"]
            .as_str()
            .expect("a message is a string");
        assert!(
            message.starts_with("the repack did not finish: Pack "),
            "{message}"
        );
        assert!(message.contains(said), "{message}");
        assert!(message.contains("nothing was repacked"), "{message}");
    }
}

// A prune that met Storage not answering is `storage`, as every flow's is.
#[test]
fn a_prune_storage_failed_answers_storage() {
    let error = Error::from(PruneError::Commit(CommitError::Storage(
        StorageError::Rejected {
            status: 503,
            detail: "unavailable".to_owned(),
            source: None,
        },
    )));
    assert_eq!(failed("prune", error)["error"]["kind"], "storage");
}

// Each refusal of a rename is named by its own kind, with the sentence the
// text form prints, and none of them is mistaken for the flow failing.
#[test]
fn each_rename_refusal_answers_its_own_kind() {
    for (refusal, kind, said) in [
        (
            RenameRefusal::NothingAt {
                path: path("albums/a.jpg"),
            },
            "nothing_to_rename",
            "the Library holds no Entry at or under \"albums/a.jpg\"",
        ),
        (
            RenameRefusal::SamePath,
            "same_path",
            "the new Entry Path is the one it already has",
        ),
        (
            RenameRefusal::ReservedNamespace {
                path: path(".coffret-derived/a.jpg"),
            },
            "reserved_namespace",
            "keeps for derived Entries",
        ),
        (
            RenameRefusal::IntoItself,
            "into_itself",
            "a folder cannot be renamed to a path under itself",
        ),
        (
            RenameRefusal::DestinationTaken {
                path: path("albums/b.jpg"),
            },
            "destination_taken",
            "another Entry already stands at \"albums/b.jpg\"",
        ),
        (
            RenameRefusal::FileAndFolder {
                path: path("notes"),
            },
            "file_and_folder",
            "would make \"notes\" both a file and a folder",
        ),
    ] {
        let error = Error::from(RenameError::Refused(refusal));
        let answered = failed("rename", error);
        assert_eq!(answered["error"]["kind"], kind, "{answered}");
        assert_eq!(answered["exit_status"], 1);
        let message = answered["error"]["message"]
            .as_str()
            .expect("a message is a string");
        assert!(
            message.starts_with("the rename did not finish: the rename was refused: "),
            "{message}"
        );
        assert!(message.contains(said), "{message}");
    }
}

// A rename another device's commit leaves no way to carry over is the commit's
// conflict, whose sentence says to run it again; it is the rename's failure,
// not a refusal of what was asked.
#[test]
fn a_rename_that_lost_a_race_says_to_run_it_again() {
    let error = Error::from(RenameError::Commit(coffret_device::CommitFailure {
        error: Box::new(CommitError::RebaseConflict {
            pending: PendingChange::Rename(EntryRef::new(container(0x11), EntryNumber::FIRST)),
            record: coffret_device::Generation::new(7).expect("a small generation is one"),
            rule: RebaseRule::RenamedEntryRenamed,
            path: path("albums/cover.jpg"),
        }),
        repairs: Vec::new(),
    }));

    let answered = failed("rename", error);
    assert_eq!(answered["error"]["kind"], "rename", "{answered}");
    assert_eq!(answered["exit_status"], 1);
    let message = answered["error"]["message"]
        .as_str()
        .expect("a message is a string");
    assert!(
        message.starts_with("the rename did not finish: "),
        "{message}"
    );
    assert!(message.contains("renamed the same Entry"), "{message}");
    assert!(message.contains("running again plans afresh"), "{message}");
}

// A Journal record this build is too old to apply stops the catch-up, whichever
// flow met it, and is named for what a person does about it (spec: FM-9,
// FM-15).
#[test]
fn a_record_needing_a_newer_build_answers_newer_build_needed() {
    let error = Error::CatchUp {
        cause: Box::new(CommitError::Format(
            FormatError::JournalRecordNeedsNewerBuild {
                generation: coffret_device::Generation::FIRST,
                required: 4,
                implemented: 3,
            },
        )),
    };

    let answered = failed("sync", error);
    assert_eq!(
        answered["error"]["kind"], "newer_build_needed",
        "{answered}"
    );
    let message = answered["error"]["message"]
        .as_str()
        .expect("a message is a string");
    assert!(message.contains("newer build of coffret"), "{message}");
}

// CK-9, FM-15, FM-16: a Library whose Journal records, or whose checkpoint — a
// whole-Library Snapshot met by a catch-up or by a restore from nothing —
// predate the schema this build reads is not a broken one, and not a sync that
// failed: it is named for what a person does about it, and the advice says to
// make it again.
#[test]
fn a_record_or_a_snapshot_of_an_older_schema_answers_library_predates_format() {
    let older = [
        FormatError::UnsupportedJournalRecordSchema { schema: 2 },
        FormatError::UnsupportedIndexSnapshotSchema { schema: 5 },
    ];
    for error in older.iter().flat_map(|older| {
        [
            Error::CatchUp {
                cause: Box::new(CommitError::Format(older.clone())),
            },
            Error::from(SyncError::Commit(coffret_device::CommitFailure::from(
                CommitError::Format(older.clone()),
            ))),
        ]
    }) {
        let answered = failed("sync", error);
        assert_eq!(
            answered["error"]["kind"], "library_predates_format",
            "{answered}"
        );
        let advice = answered["error"]["advice"]
            .as_array()
            .expect("advice is a list");
        assert_eq!(advice.len(), 1, "{answered}");
        let advice = advice[0].as_str().expect("advice is a string");
        assert!(advice.contains("predates this build's format"), "{advice}");
        assert!(advice.contains("coffret init"), "{advice}");
    }
}

// An epoch this device holds no key for, whichever flow met it, by the kind the
// explorer's server gives it.
#[test]
fn an_epoch_answers_epoch() {
    let error = Error::from(SyncError::Commit(coffret_device::CommitFailure {
        error: Box::new(CommitError::EpochActivated {
            generation: coffret_device::Generation::FIRST,
        }),
        repairs: Vec::new(),
    }));

    let answered = failed("sync", error);
    assert_eq!(answered["error"]["kind"], "epoch", "{answered}");
}

// A Library listing two control objects under one name, whichever flow met
// it, by the commit refusal's own variant: no flow reads or writes such a
// Library, so a script branches on the Library rather than on the flow
// (spec: FM-12).
#[test]
fn two_control_objects_of_one_name_answer_duplicate_control_object() {
    let error = Error::from(SyncError::Commit(coffret_device::CommitFailure {
        error: Box::new(CommitError::DuplicateControlObject {
            object: coffret_device::ControlObjectName::head(coffret_device::Generation::FIRST),
            first: coffret_device::ObjectRef::new("1AbcFirstHandle"),
            second: coffret_device::ObjectRef::new("1XyzSecondHandle"),
        }),
        repairs: Vec::new(),
    }));

    let answered = failed("sync", error);
    assert_eq!(
        answered["error"]["kind"], "duplicate_control_object",
        "{answered}"
    );
    // Both objects' handles are in the line, since the name alone does not
    // tell them apart.
    let message = answered["error"]["message"].as_str().expect("a message");
    assert!(message.contains("1AbcFirstHandle"), "{message}");
    assert!(message.contains("1XyzSecondHandle"), "{message}");
}

// Flags that leave a provider short, which the shell refuses itself once the
// parser has let them through: a kind of their own rather than `other`, with
// the command and the log named, since the command had started.
#[test]
fn flags_that_leave_a_provider_short_answer_flags_missing() {
    let error = Refusal::FlagsMissing {
        provider: "--s3",
        needs: "--bucket and --prefix",
    };

    assert_eq!(
        failed("join", error),
        json!({
            "version": 1,
            "command": "join",
            "exit_status": 1,
            "log": LOG,
            "answer": null,
            "error": {
                "kind": "flags_missing",
                "message": "--s3 needs --bucket and --prefix",
                "advice": [],
            },
            "findings": [],
        }),
    );
}

// A new Passphrase typed differently the second time at the prompt, as
// `change-passphrase` meets it: no terminal reaches the built binary's cases,
// so the kind it answers is pinned here over the refusal the shell hands the
// device layer.
#[test]
fn two_differing_new_passphrases_answer_passphrases_differ() {
    let error = Error::PassphraseNotGiven {
        cause: Box::new(coffret_shell::Error::PassphrasesDiffer),
    };

    let answered = failed("change-passphrase", error);
    assert_eq!(answered["command"], "change-passphrase", "{answered}");
    assert_eq!(
        answered["error"]["kind"], "passphrases_differ",
        "{answered}"
    );
}

// A Passphrase chosen at a terminal that sent bytes that are not UTF-8: named
// after the shell's refusal, as two differing readings are.
#[test]
fn a_chosen_passphrase_that_is_not_text_answers_passphrase_not_text() {
    let error = Error::PassphraseNotGiven {
        cause: Box::new(coffret_shell::Error::PassphraseNotText),
    };

    let answered = failed("init", error);
    assert_eq!(
        answered["error"]["kind"], "passphrase_not_text",
        "{answered}"
    );
}

// An empty Recovery Code, as `join` meets it: named after the shell's refusal
// rather than the device layer's wrapper over it, as a refused Passphrase is.
#[test]
fn an_empty_recovery_code_answers_empty_recovery_code() {
    let error = Error::RecoveryCodeNotGiven {
        cause: Box::new(coffret_shell::Error::EmptyRecoveryCode {
            from: coffret_shell::Source::StandardInput,
        }),
    };

    let answered = failed("join", error);
    assert_eq!(
        answered["error"]["kind"], "empty_recovery_code",
        "{answered}"
    );
}

// A client secret variable set to an empty value: refused by name, in the
// sentence that says what to do about it.
#[test]
fn an_empty_client_secret_answers_empty_client_secret() {
    let error = Refusal::EmptyClientSecret;

    assert_eq!(
        failed("init", error),
        json!({
            "version": 1,
            "command": "init",
            "exit_status": 1,
            "log": LOG,
            "answer": null,
            "error": {
                "kind": "empty_client_secret",
                "message": "COFFRET_DRIVE_CLIENT_SECRET is set to an empty value; set it to \
                            the secret the client was registered with, or unset it where the \
                            client was registered without one",
                "advice": [],
            },
            "findings": [],
        }),
    );
}

// And one that is not Unicode, which is told apart from an empty one: the two
// are put right differently.
#[test]
fn a_client_secret_that_is_not_unicode_answers_client_secret_not_unicode() {
    let error = Refusal::ClientSecretNotUnicode;

    assert_eq!(
        failed("join", error),
        json!({
            "version": 1,
            "command": "join",
            "exit_status": 1,
            "log": LOG,
            "answer": null,
            "error": {
                "kind": "client_secret_not_unicode",
                "message": "COFFRET_DRIVE_CLIENT_SECRET is not valid Unicode",
                "advice": [],
            },
            "findings": [],
        }),
    );
}

// No secret beyond what the text form prints: an S3 Library's endpoint and a
// Drive Library's client are nowhere in where the Library is said to be.
#[test]
fn where_a_library_is_says_nothing_about_how_to_reach_it() {
    let drive = ProviderSettings::Drive {
        folder_id: "1a2B3c".to_owned(),
        client_id: "client.apps.googleusercontent.com".to_owned(),
        client_secret: Some("a secret".to_owned()),
        account: Some("default".to_owned()),
    };
    assert_eq!(
        serde_json::to_value(Storage::from(&drive)).expect("the answer is JSON"),
        json!({ "provider": "drive", "folder_id": "1a2B3c" }),
    );
}

// The version a script checks, and the help text that documents the shape,
// cannot drift apart.
#[test]
fn the_help_names_the_version_it_documents() {
    assert!(
        SHAPE.contains(&format!("version      {VERSION},")),
        "the --help text documents version {VERSION}: {SHAPE}"
    );
}
