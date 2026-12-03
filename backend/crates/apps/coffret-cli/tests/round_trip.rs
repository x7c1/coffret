//! A folder into the Library and out again, from the command line.
//!
//! One machine, one bucket, and three Libraries under three names, which is what
//! a second device is from Storage's point of view: a device that entered a
//! Recovery Code and mapped a folder of its own. Everything between is what a
//! person types — `init`, `map`, `sync`, `freeze`, `join`, `fetch` — and what
//! the round trip proves is that the bytes that come back out are the bytes that
//! went in.
//!
//! It needs an S3 implementation that really evaluates a conditional create,
//! keeps continuation tokens, and reports ETags, which is what `make
//! s3-store-it` starts. Without that environment the cases report themselves
//! skipped, so an ordinary `cargo test` neither needs Docker nor pretends to
//! have covered any of this.
//!
//! The bucket a Library is asked to live in is here for the same reason: what a
//! real implementation answers about a bucket that is not there is the one thing
//! a socket saying `200` cannot stand in for.
//!
//! Where a Pack *ends* is not proven here, and deliberately. `--target` has a
//! floor of one mebibyte, so cutting a folder into several Packs from the
//! command line would take fixtures megabytes wide — uploaded on every run of
//! this target — to reach what the freeze conformance suite reaches from a few
//! hundred bytes: it drives the usecase rather than the binary, so no flag is
//! in the way of a tiny target, and it holds the cut to both halves of its rule
//! in `a_folder_freezes_into_path_ordered_packs` and reads a multi-Pack folder
//! back onto a second device's disk in `a_second_device_fetches_a_frozen_folder`
//! (spec: PK-3, PK-4, PK-6, PK-16). Both run against this same MinIO, as
//! `s3-store`'s `freeze_conformance` target. What the freeze below is for is
//! the rest of it: that what a person typed reaches the flow, that the one-file
//! Containers a sync left are absorbed into a Pack (spec: PK-1, PK-7), and that
//! one Entry comes back out of one.

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Output;

use coffret_device::MINIMUM_PACK_TARGET;
use serde_json::{json, Value};
use support::{
    code, printed_code, printed_prefix, stderr, stdout, succeeded, write_file, Device, Minio,
    FINDINGS, PASSPHRASE, RECOVERY_CODE_PREFIX, REGION,
};

/// What the Library calls the folder every case here maps.
const PREFIX: &str = "albums";

/// How large a Pack is asked to come out in this case, in bytes before padding.
///
/// The smallest the flag takes, read off the floor itself so that the two
/// cannot drift apart: a target under one mebibyte is refused, because a person
/// thinking in gigabytes types `4` and a run under four bytes cuts one Entry per
/// Pack and looks exactly like a run that worked. The files below are a few
/// hundred bytes all told, so one Pack is what this target cuts — what the case
/// takes from the flag is that the number typed reaches the flow, and not where
/// the cut falls.
const TARGET: u64 = MINIMUM_PACK_TARGET;

/// The Passphrase the joining device chooses, which is deliberately not the one
/// the Library was created under: the stored form is per device (spec: KD-9).
const OWN_PASSPHRASE: &str = "a second device, a second passphrase";

// The whole journey, in the order a person makes it. One case rather than five,
// because each step is the state the next one runs against: a fetch has nothing
// to fetch until a sync has uploaded, and neither says anything until a second
// device has joined.
#[tokio::test]
async fn a_folder_goes_into_the_library_and_comes_back_out_of_it() {
    let Some(minio) = support::minio("round-trip") else {
        eprintln!("skipped: no S3 implementation is configured");
        return;
    };
    minio.ensure_bucket().await;
    let device = Device::new();

    // 1. A Library, a folder of files, and a sync that carries them into it.
    let created = init(&device, "a", &minio);
    let recovery_code = printed_code(&created);
    let prefix = printed_prefix(&created);

    let source = device.folder("source");
    let files = written_files(&source);
    map(&device, "a", &source);

    let synced = device.run_with(
        &["sync", "--library", "a", "--passphrase-stdin"],
        Some(PASSPHRASE),
    );
    succeeded(&synced, "sync");
    let said = summary(&synced);
    assert!(
        said.starts_with(&format!("added {}, ", files.len())),
        "the sync must say what it added: {said:?}"
    );
    let synced_head: u64 = said
        .rsplit_once("committed head ")
        .and_then(|(_, head)| head.parse().ok())
        .unwrap_or_else(|| {
            panic!("a sync that uploaded has committed a record (spec: CP-1): {said:?}")
        });

    // 2. A freeze, which puts what the sync left one Container per file into a
    //    Pack (spec: PK-1, PK-7). One Pack: these files are a few hundred bytes
    //    against the smallest target the flag takes, and where a Pack ends is
    //    the freeze conformance suite's to say, as the module doc above does.
    //    Answered in JSON, which is what pins the answer of a run that
    //    committed: the head it names is the one after the sync's.
    let target = TARGET.to_string();
    let frozen = device.run_with(
        &[
            "--json",
            "freeze",
            "--library",
            "a",
            "--under",
            PREFIX,
            "--target",
            &target,
            "--passphrase-stdin",
        ],
        Some(PASSPHRASE),
    );
    succeeded(&frozen, "freeze");
    // One Pack, because a folder this small is one under a target of the
    // smallest the flag takes; every one-file Container the sync made is
    // absorbed into it.
    assert_eq!(
        answered(&frozen)["answer"],
        json!({
            "packs": 1,
            "entries": files.len(),
            "absorbed": files.len(),
            "packed_already": 0,
            "committed_head": synced_head + 1,
            "mappings": 1,
            "file_and_folder": 0,
        }),
    );

    // 3. A second device, from the Recovery Code and the prefix `init` printed,
    //    and a fetch that fills a folder that has never held any of this. The
    //    join is told no name: the Library is called `a` there too, the name
    //    it was created with (spec: FM-15).
    let joiner = Device::new();
    let elsewhere = joiner.folder("elsewhere");
    join(&joiner, &recovery_code, &prefix, &minio);
    map(&joiner, "a", &elsewhere);

    let fetched = joiner.run_with(
        &[
            "fetch",
            "--library",
            "a",
            "--under",
            PREFIX,
            "--passphrase-stdin",
        ],
        Some(OWN_PASSPHRASE),
    );
    succeeded(&fetched, "fetch");
    let said = summary(&fetched);
    assert!(
        said.starts_with(&format!("fetched {}, ", files.len())),
        "the fetch must say what it placed: {said:?}"
    );
    assert_eq!(
        read_files(&elsewhere),
        files,
        "what comes back out must be what went in, byte for byte"
    );

    // And one Entry on its own, which reads the parcels of its Container that it
    // overlaps rather than the Container around it — and here that Container is
    // the one Pack holding every file the folder has, small enough to be one
    // parcel, so the other two files come along and are placed alongside the
    // one asked for (spec: PK-16, PK-19).
    let third = Device::new();
    let one = third.folder("one-entry");
    join(&third, &recovery_code, &prefix, &minio);
    map(&third, "a", &one);

    let (wanted, _) = files.iter().next().expect("the folder is not empty");
    let placed = third.run_with(
        &[
            "--json",
            "fetch",
            "--library",
            "a",
            "--entry",
            &format!("{PREFIX}/{wanted}"),
            "--passphrase-stdin",
        ],
        Some(OWN_PASSPHRASE),
    );
    succeeded(&placed, "fetch --entry");
    assert_eq!(
        answered(&placed)["answer"],
        json!({ "entry": "placed", "fetched": 1, "skipped": 0, "alongside": 2 }),
    );
    assert_eq!(
        read_files(&one),
        files,
        "the one Entry asked for comes with the two that share its parcel"
    );

    // 4. A file gone from the folder it was synced from. Propagating a deletion
    //    is an explicit flow of its own, so the run reports it and leaves the
    //    Library exactly as it is (spec: EP-10, PK-14) — and says so with a
    //    status a script notices without reading a line.
    std::fs::remove_file(source.join(wanted)).expect("the source file must be removable");
    let again = device.run_with(
        &["sync", "--library", "a", "--passphrase-stdin"],
        Some(PASSPHRASE),
    );
    assert_eq!(
        code(&again),
        FINDINGS,
        "a run that left something for somebody to act on says so; stderr was:\n{}",
        stderr(&again)
    );
    let reported = stdout(&again);
    assert!(
        reported.contains(&format!("surfaced {PREFIX}/{wanted}: ")),
        "the finding must name the file that is gone: {reported:?}"
    );

    // The same run again, answered in JSON: the finding is the path and the
    // reason, beside the line the text form printed for it.
    let answered_again = device.run_with(
        &["--json", "sync", "--library", "a", "--passphrase-stdin"],
        Some(PASSPHRASE),
    );
    assert_eq!(code(&answered_again), FINDINGS);
    let answer = answered(&answered_again);
    assert_eq!(answer["exit_status"], FINDINGS);
    assert_eq!(
        answer["findings"],
        json!([{
            "kind": "surfaced",
            "needs_attention": true,
            "said": reported
                .lines()
                .find(|line| line.starts_with("surfaced "))
                .expect("the text form said the finding"),
            "path": format!("{PREFIX}/{wanted}"),
            "reason": "DeletedLocally",
        }]),
    );
    assert_eq!(answer["answer"]["committed_head"], Value::Null);

    // 5. A file and a folder renamed on the first device, which uploads nothing
    //    and commits one record each (spec: FM-15, CP-1). Its own files follow
    //    at once, and the second device's follow on its next fetch, with
    //    nothing fetched again (spec: EP-10).
    let renamed = device.run_with(
        &[
            "rename",
            "--library",
            "a",
            "--from",
            &format!("{PREFIX}/second.txt"),
            "--to",
            &format!("{PREFIX}/renamed.txt"),
            "--passphrase-stdin",
        ],
        Some(PASSPHRASE),
    );
    succeeded(&renamed, "rename");
    assert_eq!(
        stdout(&renamed),
        format!(
            "renamed 1, committed head {}\n\
             relocated {PREFIX}/renamed.txt: this device's file was relocated here from \
             {PREFIX}/second.txt to follow a rename of its Entry\n",
            synced_head + 2
        ),
        "the count, then the relocation of this device's file, said as a sync says it",
    );
    let renamed_folder = device.run_with(
        &[
            "--json",
            "rename",
            "--library",
            "a",
            "--from",
            &format!("{PREFIX}/nested"),
            "--to",
            &format!("{PREFIX}/deeper/nested"),
            "--passphrase-stdin",
        ],
        Some(PASSPHRASE),
    );
    succeeded(&renamed_folder, "rename");
    assert_eq!(
        answered(&renamed_folder)["answer"],
        json!({ "renamed": 1, "folder": true, "committed_head": synced_head + 3 }),
    );
    let mut expected = files.clone();
    let second = expected.remove("second.txt").expect("written above");
    let third = expected.remove("nested/third.txt").expect("written above");
    expected.insert("renamed.txt".to_owned(), second);
    expected.insert("deeper/nested/third.txt".to_owned(), third);
    let mut on_source = expected.clone();
    on_source.remove(wanted.as_str());
    assert_eq!(
        read_files(&source),
        on_source,
        "the renaming device's files follow the renames at once"
    );

    let refetched = joiner.run_with(
        &[
            "fetch",
            "--library",
            "a",
            "--under",
            PREFIX,
            "--passphrase-stdin",
        ],
        Some(OWN_PASSPHRASE),
    );
    succeeded(&refetched, "fetch");
    let said = summary(&refetched);
    assert!(
        said.starts_with("fetched 0, containers 0, "),
        "nothing is fetched again for a rename: {said:?}"
    );
    assert_eq!(read_files(&elsewhere), expected);

    // 6. A Passphrase that is not the one the stored form was written under.
    //    Nothing is read as key material on the way to finding out (spec: DK-5),
    //    so nothing reaches Storage either.
    let before = minio.keys_under(&prefix).await;
    assert!(!before.is_empty(), "the Library has been synced by now");

    let refused = device.run_with(
        &["sync", "--library", "a", "--passphrase-stdin"],
        Some("not the Passphrase"),
    );
    assert_eq!(code(&refused), 1, "a wrong Passphrase must fail the run");
    assert_eq!(
        minio.keys_under(&prefix).await,
        before,
        "a run that never opened the Master Key cannot have written anything"
    );
}

// A bucket that is not in the implementation, which is what a mistyped one is.
// On S3 a prefix exists by being written under, so nothing else about setting a
// Library up would notice: without the question `init` asks, a person would hold
// a Recovery Code for a Library that is nowhere and find out at the first sync
// (spec: FM-18). Against a real implementation rather than a port nothing is
// listening at, because the answer under test is S3's own for a bucket that is
// not there — a refusal from a reachable, correctly signed endpoint — and no
// stub can be trusted to give it.
#[tokio::test]
async fn a_bucket_the_implementation_does_not_hold_creates_nothing() {
    let Some(minio) = support::minio("absent-bucket") else {
        eprintln!("skipped: no S3 implementation is configured");
        return;
    };
    let device = Device::new();

    // Named after the bucket the run does have, so that what separates the two
    // is only whether this one was created.
    let absent = format!("{}-absent", minio.bucket);
    let output = device.run_with(
        &[
            "init",
            "--name",
            "nowhere",
            "--s3",
            "--bucket",
            &absent,
            "--endpoint",
            &minio.endpoint,
            "--region",
            REGION,
            "--path-style",
            "--passphrase-stdin",
        ],
        Some(PASSPHRASE),
    );

    assert_eq!(
        code(&output),
        1,
        "a bucket that is not there must fail the run; stderr was:\n{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains(&absent),
        "the refusal must name the bucket: {:?}",
        stderr(&output)
    );
    // The one thing worse than the refusal would be a code for a Library that
    // does not exist anywhere.
    assert!(!stdout(&output).contains(RECOVERY_CODE_PREFIX));
    assert!(device.library_named("nowhere").is_none());
}

/// Creates the Library `name` in the bucket.
fn init(device: &Device, name: &str, minio: &Minio) -> Output {
    let output = device.run_with(
        &[
            "init",
            "--name",
            name,
            "--s3",
            "--bucket",
            &minio.bucket,
            "--prefix",
            &minio.base_prefix,
            "--endpoint",
            &minio.endpoint,
            "--region",
            REGION,
            "--path-style",
            "--passphrase-stdin",
        ],
        Some(PASSPHRASE),
    );
    succeeded(&output, "init");
    output
}

/// Takes the same Library up on `device`, from the code and prefix `init`
/// printed.
fn join(device: &Device, recovery_code: &str, prefix: &str, minio: &Minio) {
    let input = format!("{recovery_code}\n{OWN_PASSPHRASE}");
    let output = device.run_with(
        &[
            "join",
            "--recovery-code-stdin",
            "--s3",
            "--bucket",
            &minio.bucket,
            "--prefix",
            prefix,
            "--endpoint",
            &minio.endpoint,
            "--region",
            REGION,
            "--path-style",
            "--passphrase-stdin",
        ],
        Some(&input),
    );
    succeeded(&output, "join");
}

/// Records that `local_root` holds the one folder these cases work in.
fn map(device: &Device, name: &str, local_root: &Path) {
    let output = device.run(&[
        "map",
        "--library",
        name,
        "--prefix",
        PREFIX,
        local_root.to_str().expect("the folder has a usable name"),
    ]);
    succeeded(&output, "map");
}

/// The JSON object a run answered with, which is the whole of its standard
/// output.
fn answered(output: &Output) -> Value {
    serde_json::from_str(&stdout(output)).unwrap_or_else(|error| {
        panic!(
            "--json answers in one JSON object ({error}); stdout was:\n{}\nstderr was:\n{}",
            stdout(output),
            stderr(output),
        )
    })
}

/// The summary line a run printed, which is the first line of its output.
fn summary(output: &Output) -> String {
    stdout(output)
        .lines()
        .next()
        .unwrap_or_else(|| {
            panic!(
                "a run must print a summary; stderr was:\n{}",
                stderr(output)
            )
        })
        .to_owned()
}

/// Writes the folder every case here syncs, and reports what is in it.
///
/// A subfolder among them, because an Entry Path is a path rather than a name
/// and a fetch has to make the folders on its way to the file (spec: EP-9).
fn written_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let files = BTreeMap::from([
        ("first.txt".to_owned(), b"the first file".to_vec()),
        ("second.txt".to_owned(), b"the second file".to_vec()),
        (
            "nested/third.txt".to_owned(),
            b"the third file, one folder down".to_vec(),
        ),
    ]);
    for (name, contents) in &files {
        write_file(&root.join(name), contents);
    }
    files
}

/// Every file under `root`, by the path it stands at relative to it.
fn read_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];

    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("the folder must be readable") {
            let path = entry.expect("the entry must be readable").path();
            if path.is_dir() {
                // The management area is coffret's own, never content of the
                // Library, so what "comes back out" is what stands beside it
                // (spec: EP-14).
                if path.file_name().is_some_and(|name| name == ".coffret") {
                    continue;
                }
                pending.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .expect("everything found is under the root")
                .to_str()
                .expect("the folders these cases make have usable names")
                .to_owned();
            found.insert(
                relative,
                std::fs::read(&path).expect("the file must be readable"),
            );
        }
    }
    found
}
