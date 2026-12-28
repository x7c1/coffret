//! Setting a Library up from the command line, as a person does it.
//!
//! The cases here create S3 Libraries. Creating one asks the bucket whether it
//! is there at all and writes the Library's first head under its prefix, and
//! joining one asks whether the prefix holds anything of the Library. All of it
//! is answered by `support::stub_endpoint`, which stands in for a bucket in
//! memory, so the whole of `init`, `join`, `map`, `mappings` and
//! `recovery-code` is exercised in an ordinary test run. What a real
//! implementation answers is the round trip's business.

mod support;

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

use support::{
    code, printed_code, printed_library_id, printed_prefix, stderr, stdout, stub_endpoint,
    succeeded, Device, PASSPHRASE, RECOVERY_CODE_PREFIX, REGION,
};

/// Creates an S3 Library called `name` on `device`.
fn init_s3(device: &Device, name: &str) -> Output {
    let output = device.run_with(
        &[
            "init",
            "--name",
            name,
            "--s3",
            "--bucket",
            "photos",
            "--prefix",
            "archive/",
            "--endpoint",
            stub_endpoint(),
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

// The whole of what a person does to get a Library going: create it, map a
// folder, and see the mapping listed back.
#[test]
fn a_library_is_created_mapped_and_listed() {
    let device = Device::new();
    let created = init_s3(&device, "alpha");

    // The Recovery Code is on standard output, so it can be piped somewhere
    // safe; everything around it is on standard error.
    let printed = printed_code(&created);
    assert!(printed.starts_with(RECOVERY_CODE_PREFIX), "{printed}");
    // And where the Library went, in the one line a second device's `join` is
    // typed from: the bucket, and the prefix the Library ID names under the
    // base that was given (spec: FM-18).
    let said = stderr(&created);
    let library_id = said
        .lines()
        .find_map(|line| line.strip_prefix("Library ID: "))
        .unwrap_or_else(|| panic!("init must name the Library it created: {said:?}"));
    assert!(
        said.lines()
            .any(|line| line == format!("On Storage: s3://photos/archive/coffret-{library_id}/")),
        "init must say where on Storage the Library is: {said:?}"
    );

    let albums = device.folder("albums");
    let mapped = device.run(&[
        "map",
        "--library",
        "alpha",
        "--prefix",
        "albums",
        albums.to_str().expect("the folder has a usable name"),
    ]);
    succeeded(&mapped, "map");

    let listed = device.run(&["mappings", "--library", "alpha"]);
    succeeded(&listed, "mappings");
    let listed = stdout(&listed);
    assert!(
        listed.contains("albums\t") && listed.contains(albums.to_str().unwrap()),
        "the mapping must be listed: {listed:?}"
    );
}

// Moving a mapping takes everything under the old root out of the Library's
// reach on this device, so a person who typed the wrong prefix has to be told
// what they just moved rather than left to find out.
#[test]
fn remapping_a_prefix_says_what_it_was_at() {
    let device = Device::new();
    init_s3(&device, "moving");
    let first = device.folder("albums");
    let second = device.folder("albums-moved");

    let mapped = device.run(&[
        "map",
        "--library",
        "moving",
        "--prefix",
        "albums",
        first.to_str().unwrap(),
    ]);
    succeeded(&mapped, "map");
    assert!(
        !stderr(&mapped).contains("was at"),
        "the first mapping replaced nothing: {:?}",
        stderr(&mapped)
    );

    let moved = device.run(&[
        "map",
        "--library",
        "moving",
        "--prefix",
        "albums",
        second.to_str().unwrap(),
    ]);
    succeeded(&moved, "map");
    let said = stderr(&moved);
    assert!(
        said.contains(&format!(
            "albums was at {}; it is now at {}.",
            first.canonicalize().unwrap().display(),
            second.canonicalize().unwrap().display()
        )),
        "moving a mapping must say what it moved: {said:?}"
    );
}

// The code is written out again from the stored form rather than kept, so
// asking for it again with the Passphrase yields the same one.
#[test]
fn the_recovery_code_is_printed_again_for_whoever_knows_the_passphrase() {
    let device = Device::new();
    let first = printed_code(&init_s3(&device, "again"));

    let output = device.run_with(
        &["recovery-code", "--library", "again", "--passphrase-stdin"],
        Some(PASSPHRASE),
    );
    succeeded(&output, "recovery-code");
    assert_eq!(printed_code(&output), first);
}

// DK-5: a Passphrase that does not open the stored form yields no code rather
// than a different one, and the run says so by failing.
#[test]
fn a_wrong_passphrase_prints_no_recovery_code() {
    let device = Device::new();
    init_s3(&device, "guarded");

    let output = device.run_with(
        &[
            "recovery-code",
            "--library",
            "guarded",
            "--passphrase-stdin",
        ],
        Some("not the Passphrase"),
    );

    assert_eq!(code(&output), 1, "a wrong Passphrase must not succeed");
    assert!(
        !stdout(&output).contains(RECOVERY_CODE_PREFIX),
        "nothing that looks like a code may be printed: {:?}",
        stdout(&output)
    );
}

// A name nobody can read is refused before a Passphrase is read: the
// Passphrase is asked for through a callback the device layer only reaches once
// every refusal that needs no key has passed, so a script giving such a name is
// told that rather than told that its empty Passphrase protects nothing.
// Refused with nothing on standard input, which is the point of the case.
#[test]
fn a_name_nobody_can_read_is_refused_before_a_passphrase_is_read() {
    let device = Device::new();

    let output = device.run(&[
        "init",
        "--name",
        "tab\there",
        "--s3",
        "--bucket",
        "photos",
        "--endpoint",
        stub_endpoint(),
        "--region",
        REGION,
        "--path-style",
        "--passphrase-stdin",
    ]);

    assert_eq!(code(&output), 1);
    assert!(!stdout(&output).contains(RECOVERY_CODE_PREFIX));
    let said = stderr(&output);
    assert!(
        said.contains("cannot name a Library"),
        "the refusal must be the one about the name, not about the Passphrase: {said:?}"
    );
}

// FM-15: a name is the Library's and not a directory's, so a second Library of
// one name is a Library of its own — and a command naming either is refused
// with both IDs, which `--library-id` then picks from.
#[test]
fn two_libraries_of_one_name_are_told_apart_by_their_ids() {
    let device = Device::new();
    let first = init_s3(&device, "twice");
    let second = init_s3(&device, "twice");
    let first_id = printed_library_id(&first);
    let second_id = printed_library_id(&second);
    assert_ne!(first_id, second_id);

    let output = device.run(&["recovery-code", "--library", "twice", "--passphrase-stdin"]);
    assert_eq!(code(&output), 1);
    let said = stderr(&output);
    assert!(
        said.contains(&first_id) && said.contains(&second_id),
        "the refusal names both IDs: {said}"
    );

    for id in [&first_id, &second_id] {
        let output = device.run_with(
            &["recovery-code", "--library-id", id, "--passphrase-stdin"],
            Some(PASSPHRASE),
        );
        succeeded(&output, "recovery-code --library-id");
    }
    let both = device.run(&[
        "recovery-code",
        "--library",
        "twice",
        "--library-id",
        &first_id,
    ]);
    assert_eq!(code(&both), 1, "the two flags are never given together");
}

// The prompt refuses an empty Passphrase, and so must the line a script pipes:
// otherwise the one way of creating a Library that nobody watches is the one
// that would store a Master Key protected by nothing.
#[test]
fn an_empty_passphrase_from_a_script_creates_nothing() {
    let device = Device::new();

    let output = device.run_with(
        &[
            "init",
            "--name",
            "unprotected",
            "--s3",
            "--bucket",
            "photos",
            "--endpoint",
            stub_endpoint(),
            "--region",
            REGION,
            "--path-style",
            "--passphrase-stdin",
        ],
        Some(""),
    );

    assert_eq!(
        code(&output),
        1,
        "an empty Passphrase must not create a Library"
    );
    assert!(!stdout(&output).contains(RECOVERY_CODE_PREFIX));
    assert!(device.library_named("unprotected").is_none());
}

// `--version` is answered by the parser, before any Library is looked for, and
// with the workspace's version rather than one of the binary's own.
#[test]
fn the_binary_answers_version_with_the_workspace_version() {
    let device = Device::new();

    let output = device.run(&["--version"]);

    assert_eq!(code(&output), 0, "--version is an answer, not a refusal");
    assert_eq!(
        stdout(&output).trim(),
        format!("coffret {}", env!("CARGO_PKG_VERSION")),
        "the answer names the binary and the workspace's version"
    );
}

// The flags say where the Library goes, and exactly one of them has to.
#[test]
fn a_provider_has_to_be_named_and_only_one_of_them() {
    let device = Device::new();

    for arguments in [
        vec!["init", "--name", "nowhere", "--passphrase-stdin"],
        vec![
            "init",
            "--name",
            "everywhere",
            "--drive",
            "--parent",
            "1a2B3c",
            "--s3",
            "--bucket",
            "photos",
            "--passphrase-stdin",
        ],
        // `--s3` without a bucket names no bucket to put it in.
        vec!["init", "--name", "unbucketed", "--s3", "--passphrase-stdin"],
        // A flag the chosen provider knows nothing about is refused rather
        // than ignored: accepting this one would look like the Library had
        // been put at that endpoint. Everything `--drive` needs is given, so
        // the endpoint is the only thing left for the refusal to be about.
        vec![
            "init",
            "--name",
            "confused",
            "--drive",
            "--parent",
            "1a2B3c",
            "--client-id",
            "someone.apps.googleusercontent.com",
            "--endpoint",
            "http://127.0.0.1:19000",
            "--passphrase-stdin",
        ],
        vec![
            "init",
            "--name",
            "confused",
            "--s3",
            "--bucket",
            "photos",
            "--parent",
            "1a2B3c",
            "--passphrase-stdin",
        ],
    ] {
        let output = device.run_with(&arguments, Some(PASSPHRASE));
        assert_eq!(
            code(&output),
            1,
            "{arguments:?} must not create a Library; stderr was:\n{}",
            stderr(&output)
        );
    }

    // A Drive Library has to be told which folder to go in: the top of My
    // Drive is never what was meant, and it is what Drive does with a create
    // that names no parent. The flags are read before the Passphrase is asked
    // for, so the run refuses with nothing on standard input and says which
    // flag is missing without a word about the Passphrase. The match is on the
    // capitalised word every prompt and every refusal about the Passphrase
    // uses, because the usage clap prints alongside the refusal quotes
    // `--passphrase-stdin` back.
    let unparented = device.run_with(
        &[
            "init",
            "--name",
            "unparented",
            "--drive",
            "--client-id",
            "someone.apps.googleusercontent.com",
            "--passphrase-stdin",
        ],
        None,
    );
    assert_eq!(code(&unparented), 1);
    let said = stderr(&unparented);
    assert!(
        said.contains("--parent"),
        "the refusal must name the flag that is missing:\n{said}"
    );
    assert!(
        !said.contains("Passphrase"),
        "nothing was asked of the Passphrase before the flags were read:\n{said}"
    );

    assert!(!device.libraries().exists() || device.libraries().read_dir().unwrap().count() == 0);
}

// FM-18: a join of a Library in Google Drive may leave the folder out, and gets
// as far as the Recovery Code, which is refused here before Drive is asked
// anything.
#[test]
fn a_join_from_drive_needs_no_folder() {
    let device = Device::new();
    let output = device.run_with(
        &[
            "join",
            "--drive",
            "--client-id",
            "someone.apps.googleusercontent.com",
            "--recovery-code-stdin",
            "--passphrase-stdin",
        ],
        Some("not-a-code\na passphrase\n"),
    );
    let said = stderr(&output);
    assert_eq!(code(&output), 1, "stderr was:\n{said}");
    assert!(said.contains("Recovery Code"), "stderr was:\n{said}");
    assert!(!said.contains("--folder-id"), "stderr was:\n{said}");
}

// The OAuth client arrives one way each, and the flags are what say so.
//
// The id is typed, because it decides which application a Library is created
// as and nothing in the output or the settings afterwards says where it came
// from: taken from the environment, an `init` run in a directory whose `.envrc`
// names a test client would put an everyday Library under that project without
// a word. The secret goes the other way — it is configuration the Library
// stores and re-reads on every refresh rather than a secret a person holds, so
// it comes from COFFRET_DRIVE_CLIENT_SECRET, and having no flag is what keeps
// it out of the shell history and the process table, the exposure DK-10 closes
// for the two secrets a person does hold.
#[test]
fn a_drive_library_is_told_its_client_id_and_is_not_told_the_secret() {
    // What stands after the flag that no longer exists. As far as anything here
    // can tell it is the secret itself, so no part of the answer may repeat it.
    const TYPED: &str = "not-in-argv";

    let device = Device::new();

    for (arguments, named) in [
        (
            vec![
                "init",
                "--name",
                "clientless",
                "--drive",
                "--parent",
                "1a2B3c",
                "--passphrase-stdin",
            ],
            "--client-id",
        ),
        (
            vec![
                "join",
                "--drive",
                "--folder-id",
                "1a2B3c",
                "--recovery-code-stdin",
                "--passphrase-stdin",
            ],
            "--client-id",
        ),
        (
            vec![
                "init",
                "--name",
                "secretive",
                "--drive",
                "--parent",
                "1a2B3c",
                "--client-id",
                "someone.apps.googleusercontent.com",
                "--client-secret",
                TYPED,
                "--passphrase-stdin",
            ],
            "--client-secret",
        ),
    ] {
        let output = device.run_with(&arguments, Some(PASSPHRASE));
        let said = stderr(&output);
        assert_eq!(
            code(&output),
            1,
            "{arguments:?} must not create a Library; stderr was:\n{said}"
        );
        // Named, so that the way through is in the refusal rather than in the
        // help somebody has to go and ask for.
        assert!(
            said.contains(named),
            "the refusal for {arguments:?} must name {named}; stderr was:\n{said}"
        );
        // DK-10: naming the flag is the half that helps. The other half is that
        // what was written after it is never written back — which is why the
        // `--client-secret` case is answered by this shell rather than left to
        // the parser, whose own message for an unknown flag quotes it.
        assert!(
            !said.contains(TYPED),
            "the refusal for {arguments:?} must not repeat what was typed; stderr was:\n{said}"
        );
    }

    assert!(!device.libraries().exists() || device.libraries().read_dir().unwrap().count() == 0);
}

// The variable has three readings and only two of them are a client: set to a
// secret, and unset for a client registered without one. Set to an empty value
// is the third, and it is neither — it is an `.envrc` or a CI secret that
// resolved to nothing. Read as "no secret" it would send the run on to a
// consent and then to a token exchange that fails about the grant, so the
// refusal happens here instead, where the environment is still what it is
// about.
//
// The binary is spawned rather than run through `Device` because what is under
// test is a variable set to one particular value, and `Device` has no way to
// set one: it takes both Drive variables out of the child's environment, which
// is what every other case here wants and the opposite of what this one does.
#[test]
fn an_empty_client_secret_is_refused_rather_than_read_as_there_being_none() {
    let state = TempDir::new().expect("a temporary directory must be available");

    let output = Command::new(env!("CARGO_BIN_EXE_coffret"))
        .args([
            "init",
            "--name",
            "emptied",
            "--drive",
            "--parent",
            "1a2B3c",
            "--client-id",
            "someone.apps.googleusercontent.com",
            "--passphrase-stdin",
        ])
        .env("COFFRET_STATE_DIR", state.path())
        .env("COFFRET_LOG_DIR", state.path().join("logs"))
        .env("COFFRET_DRIVE_CLIENT_SECRET", "")
        // Refused before anything is asked for, so there is nothing to offer.
        .stdin(Stdio::null())
        .output()
        .expect("the built binary must be runnable");

    let said = stderr(&output);
    assert_eq!(
        code(&output),
        1,
        "an empty secret must not create a Library; stderr was:\n{said}"
    );
    // The variable and the way through, so that whoever set it knows which of
    // the two readings they meant.
    assert!(
        said.contains("COFFRET_DRIVE_CLIENT_SECRET") && said.contains("unset"),
        "the refusal must name the variable and say to unset it; stderr was:\n{said}"
    );
    assert!(!state.path().join("libraries").exists());
}

// FM-18: which Library a place holds is read out of the name of its app folder,
// so somewhere that is not one is refused rather than recorded — and refused
// before a Passphrase is chosen.
#[test]
fn joining_somewhere_that_is_not_a_library_is_refused() {
    let device = Device::new();
    let created = init_s3(&device, "joinable");
    let prefix = printed_prefix(&created);

    let elsewhere = device.run(&[
        "join",
        "--recovery-code-stdin",
        "--s3",
        "--bucket",
        "photos",
        // The base the Library was created under rather than the Library's own
        // prefix: it stands for every Library kept at that location.
        "--prefix",
        "archive/",
        "--endpoint",
        stub_endpoint(),
        "--region",
        REGION,
        "--path-style",
        "--passphrase-stdin",
    ]);
    assert_eq!(code(&elsewhere), 1);
    let said = stderr(&elsewhere);
    assert!(said.contains("is not where a Library lives"), "{said}");
    assert!(!said.contains("standard input ended"), "{said}");

    // A Library already on this device is refused the same way: it is joined
    // once, and the prefix says which Library it is before anything is read.
    let again = device.run(&[
        "join",
        "--recovery-code-stdin",
        "--s3",
        "--bucket",
        "photos",
        "--prefix",
        &prefix,
        "--endpoint",
        stub_endpoint(),
        "--region",
        REGION,
        "--path-style",
        "--passphrase-stdin",
    ]);
    assert_eq!(code(&again), 1);
    let said = stderr(&again);
    assert!(said.contains("is already at"), "{said}");
    assert!(!said.contains("standard input ended"), "{said}");

    // And a code that is not one is refused, whatever place it is offered with
    // (spec: KD-11), on a device that does not hold the Library yet.
    let joiner = Device::new();
    let mistyped = joiner.run_with(
        &[
            "join",
            "--recovery-code-stdin",
            "--s3",
            "--bucket",
            "photos",
            "--prefix",
            &prefix,
            "--endpoint",
            stub_endpoint(),
            "--region",
            REGION,
            "--path-style",
            "--passphrase-stdin",
        ],
        Some("coffret1not-a-code"),
    );
    assert_eq!(code(&mistyped), 1);
    assert!(
        !joiner.libraries().exists() || joiner.libraries().read_dir().unwrap().count() == 0,
        "nothing is left on the joining device"
    );
}

#[test]
fn join_reads_the_recovery_code_then_the_new_passphrase_from_separate_lines() {
    let device = Device::new();
    let created = init_s3(&device, "source");
    let recovery_code = printed_code(&created);
    let prefix = printed_prefix(&created);
    let joined_passphrase = "a passphrase belonging to the joined device";
    let input = format!("{recovery_code}\n{joined_passphrase}");
    let joiner = Device::new();

    let joined = joiner.run_with(
        &[
            "join",
            "--recovery-code-stdin",
            "--s3",
            "--bucket",
            "photos",
            "--prefix",
            &prefix,
            "--endpoint",
            stub_endpoint(),
            "--region",
            REGION,
            "--path-style",
            "--passphrase-stdin",
        ],
        Some(&input),
    );

    succeeded(&joined, "join");
    // FM-15: joined with no name, it carries the one it was created with.
    assert!(joiner.library_named("source").is_some());
    assert!(!stdout(&joined).contains(&recovery_code));
    assert!(!stderr(&joined).contains(&recovery_code));

    // The Library this joins was created a moment ago and never synced, and
    // its prefix holds its first head all the same (spec: CP-2), so the join
    // finds it and says nothing about an empty place — that word is kept for a
    // prefix that holds nothing of a Library.
    let said = stderr(&joined);
    assert!(
        !said.contains("Storage holds nothing of this Library yet."),
        "{said}"
    );

    let reopened = joiner.run_with(
        &["recovery-code", "--library", "source", "--passphrase-stdin"],
        Some(joined_passphrase),
    );
    succeeded(&reopened, "recovery-code on the joined device");
    assert_eq!(printed_code(&reopened), recovery_code);
}

#[test]
fn join_reports_missing_invalid_and_overlong_input_without_leaking_it() {
    let device = Device::new();
    let created = init_s3(&device, "input-errors");
    let prefix = printed_prefix(&created);
    let device = Device::new();
    let arguments = [
        "join",
        "--recovery-code-stdin",
        "--s3",
        "--bucket",
        "photos",
        "--prefix",
        &prefix,
        "--endpoint",
        stub_endpoint(),
        "--region",
        REGION,
        "--path-style",
        "--passphrase-stdin",
    ];

    let missing = device.run(&arguments);
    assert_eq!(code(&missing), 1);
    assert!(
        stderr(&missing).contains("standard input ended before a Recovery Code was given"),
        "{}",
        stderr(&missing)
    );

    for (input, refusal, secret_fragment) in [
        (String::new(), "an empty line is not a Recovery Code", None),
        (
            "private-invalid-recovery-code".to_owned(),
            "what was entered is not a Recovery Code",
            Some("private-invalid-recovery-code"),
        ),
        (
            "private-overlong-recovery-code".repeat(12),
            "the Recovery Code line is longer than 256 bytes",
            Some("private-overlong-recovery-code"),
        ),
    ] {
        let refused = device.run_with(&arguments, Some(&input));
        assert_eq!(code(&refused), 1);
        let out = stdout(&refused);
        let said = stderr(&refused);
        assert!(said.contains(refusal), "{said}");
        if let Some(secret_fragment) = secret_fragment {
            assert!(!out.contains(secret_fragment), "{out}");
            assert!(!said.contains(secret_fragment), "{said}");
        }
        assert!(
            !device.libraries().exists() || device.libraries().read_dir().unwrap().count() == 0
        );
    }
}

// DK-10: what `join` offers is the prompt or standard input, and no option
// that would take either secret as an argument — the spelling that once did is
// refused, and the refusal does not repeat the value it was handed. The help
// also states the order the two lines come in, since that is the only place a
// script writer looks for it.
#[test]
fn join_help_names_only_secret_input_and_states_the_two_line_order() {
    let device = Device::new();
    let help = device.run(&["join", "--help"]);
    succeeded(&help, "join --help");
    let help = stdout(&help)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(help.contains("--recovery-code-stdin"), "{help}");
    assert!(!help.contains("--recovery-code <"), "{help}");
    assert!(
        help.contains("Recovery Code on the first line and this device's Passphrase on the next"),
        "{help}"
    );

    let rejected = device.run(&["join", "--recovery-code", "old-argv-value"]);
    assert_eq!(code(&rejected), 1);
    assert!(!stderr(&rejected).contains("old-argv-value"));
}

/// A value no run could produce and no message could hold by accident, so
/// finding it anywhere is finding it having been echoed back.
const TYPED_SECRET: &str = "coffret1-sentinel-5b7e91d4-never-echoed";

// KD-11, DK-10: `--recovery-code-stdin` takes no value, and a script migrating
// from a spelling that did may still write one after it. What follows the flag
// is then the Recovery Code — the Master Key in the form a person writes down —
// and an argument parser that meets an argument it did not expect refuses it by
// quoting it, onto standard error and into whatever collects that. So the run is
// refused before the parser sees it, and what is said is what the flag is.
//
// `--passphrase-stdin` has the same shape and the same stake, so it is here
// too: the two are what a scripted join gives on its two lines.
#[test]
fn a_value_after_recovery_code_stdin_is_not_echoed() {
    let device = Device::new();
    // Both flags, and both spellings a shell offers for handing an option a
    // value: a guard that caught only the separate token would leave the other.
    for typed in [
        format!("--recovery-code-stdin {TYPED_SECRET}"),
        format!("--recovery-code-stdin={TYPED_SECRET}"),
        format!("--passphrase-stdin {TYPED_SECRET}"),
        format!("--passphrase-stdin={TYPED_SECRET}"),
    ] {
        let mut arguments = vec![
            "join",
            "--s3",
            "--bucket",
            "photos",
            "--prefix",
            "archive/coffret-0123456789abcdef/",
            "--endpoint",
            stub_endpoint(),
            "--region",
            REGION,
            "--path-style",
        ];
        arguments.extend(typed.split(' '));
        let flag = typed
            .split([' ', '='])
            .next()
            .expect("the flag is the first word");

        let refused = device.run(&arguments);
        let said = stderr(&refused);
        let answered = stdout(&refused);

        assert_ne!(
            code(&refused),
            0,
            "a value typed as `{typed}` is refused: {said}{answered}",
        );
        assert!(
            !said.contains(TYPED_SECRET) && !answered.contains(TYPED_SECRET),
            "what was typed as `{typed}` is never repeated: {said}{answered}",
        );
        // And the person is left knowing what to do instead, which is the whole
        // of what the refusal is for.
        assert!(said.contains(flag), "the refusal names the flag: {said}");
        assert!(
            said.contains("takes no value") && said.contains("standard input"),
            "and says the flag carries none and where the secret goes: {said}",
        );
        // And knowing that the secret they typed is one that has been seen.
        // Refusing the run keeps it out of this binary's output; it does not
        // take it out of the argument list it already travelled in or out of
        // whatever the shell records, and a refusal that read as a usage error
        // would leave a Recovery Code that leaked being treated as one that did
        // not.
        assert!(
            said.contains("having been seen"),
            "and that what was already typed is past saving: {said}",
        );
        // Nothing of the Library was made on the way to refusing it.
        assert!(device.library_named("beta").is_none());
    }
}

// DK-10: a person who has not read the help may simply type the secret where an
// argument goes — after `join`, after `sync`, or on its own in the place a
// subcommand belongs. Nothing in front of it says what it is, so nothing can
// catch it before the argument parser; the parser meets it as an argument it did
// not expect and would refuse it by quoting it, which is the Recovery Code or
// the Passphrase on standard error. So the parser's refusal is read before it is
// printed, and what is said in its place names no argument at all.
#[test]
fn a_secret_typed_as_a_bare_argument_is_not_echoed() {
    let device = Device::new();
    for arguments in [
        vec![
            "join",
            "--s3",
            "--bucket",
            "photos",
            "--prefix",
            "archive/coffret-0123456789abcdef/",
            "--endpoint",
            stub_endpoint(),
            "--region",
            REGION,
            "--path-style",
            TYPED_SECRET,
        ],
        vec!["sync", "--library", "beta", TYPED_SECRET],
        // And the top level, where a Recovery Code pasted on its own lands: the
        // parser calls that an unrecognized subcommand, and quotes it too.
        vec![TYPED_SECRET],
    ] {
        let refused = device.run(&arguments);
        let said = stderr(&refused);
        let answered = stdout(&refused);

        assert_ne!(
            code(&refused),
            0,
            "a secret typed as an argument is refused: {said}{answered}",
        );
        assert!(
            !said.contains(TYPED_SECRET) && !answered.contains(TYPED_SECRET),
            "what was typed as {arguments:?} is never repeated: {said}{answered}",
        );
        // And the person is left knowing where the two secrets do go, which is
        // the whole of what the refusal is for.
        assert!(
            said.contains("takes no such argument"),
            "the refusal says the command takes no such argument: {said}",
        );
        assert!(
            said.contains("--passphrase-stdin") && said.contains("--recovery-code-stdin"),
            "and where a script gives each secret instead: {said}",
        );
        // And knowing that what they typed is past saving: refusing the run
        // keeps it out of this binary's output, but not out of the argument
        // list it already travelled in or out of whatever the shell records.
        assert!(
            said.contains("having been seen"),
            "and that what was already typed is past saving: {said}",
        );
        // Nothing of the Library was made on the way to refusing it.
        assert!(device.library_named("beta").is_none());
    }
}

// DK-10 for the scripts this repository runs itself: they hand both secrets
// over on the pipe, in the two-line order, and put neither in argv — a code in
// a command line would be a code in a process listing and in whatever
// transcript the run leaves behind.
#[test]
fn active_round_trip_scripts_keep_the_recovery_code_out_of_join_arguments() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    for relative in ["scripts/e2e-it.sh", "scripts/drive-round-trip-it.sh"] {
        let script =
            fs::read_to_string(root.join(relative)).expect("the active script is readable");
        assert!(script.contains("--recovery-code-stdin"), "{relative}");
        let code_piped = script
            .find("printf '%s\\n' \"$recovery_code\"")
            .unwrap_or_else(|| panic!("{relative} must feed the code through the pipe"));
        let passphrase_piped = script
            .find("printf '%s\\n' \"$PASSPHRASE\"")
            .unwrap_or_else(|| panic!("{relative} must feed the Passphrase through the pipe"));
        assert!(
            code_piped < passphrase_piped,
            "{relative} must feed the code before the Passphrase"
        );
        // Every way a shell hands an option a value, rather than the one
        // spelling these scripts used to carry: a guard tied to one variable
        // name would pass a rewrite that put the code back in argv under
        // another one. Neither form appears in `--recovery-code-stdin`, where
        // what follows the option name is `-stdin`.
        for argv_form in ["--recovery-code ", "--recovery-code="] {
            assert!(
                !script.contains(argv_form),
                "{relative} must not put the code in argv or a command transcript"
            );
        }
    }
}

// On S3 nothing about setting a Library up would notice a bucket that is not
// there, so `init` asks — and a person hears it now rather than at the first
// sync, with a Recovery Code already written down for a Library that is nowhere.
#[test]
fn a_bucket_that_does_not_answer_creates_nothing() {
    let device = Device::new();

    // A port nothing is listening at, which is what a mistyped endpoint and an
    // implementation that is not running both look like.
    let output = device.run_with(
        &[
            "init",
            "--name",
            "nowhere",
            "--s3",
            "--bucket",
            "absent-bucket",
            "--endpoint",
            "http://127.0.0.1:1",
            "--region",
            REGION,
            "--path-style",
            "--passphrase-stdin",
        ],
        Some(PASSPHRASE),
    );

    assert_eq!(code(&output), 1);
    assert!(
        stderr(&output).contains("absent-bucket"),
        "the refusal must name the bucket: {:?}",
        stderr(&output)
    );
    assert!(!stdout(&output).contains(RECOVERY_CODE_PREFIX));
    assert!(device.library_named("nowhere").is_none());
}

// EP-2: `--under` is read before the Passphrase is asked for. A path with a
// trailing separator is the caller's own typo, and nobody should have to type a
// secret to be told about one — so the run refuses with an empty standard input
// under it and never mentions the Passphrase.
#[test]
fn a_prefix_that_is_not_an_entry_path_is_refused_before_the_passphrase_is_asked() {
    let device = Device::new();
    init_s3(&device, "typo");

    let refused = device.run_with(
        &[
            "fetch",
            "--library",
            "typo",
            "--under",
            "albums/",
            "--passphrase-stdin",
        ],
        None,
    );

    assert_ne!(
        code(&refused),
        0,
        "a path that is not one is a refusal; stderr was:\n{}",
        stderr(&refused)
    );
    let said = stderr(&refused);
    assert!(
        said.contains("ends with a separator"),
        "the refusal names the part of the shape that went:\n{said}"
    );
    assert!(
        !said.to_lowercase().contains("passphrase"),
        "nothing was asked of the Passphrase before the path was read:\n{said}"
    );
}

/// The Passphrase the `change-passphrase` cases change to.
const CHANGED_PASSPHRASE: &str = "a passphrase this device chose later";

/// Changes the Passphrase of `library` on `device`, giving `input` on standard
/// input: the current Passphrase, then the new one.
fn change_passphrase(device: &Device, library: &str, input: &str, json: bool) -> Output {
    let mut arguments = vec![
        "change-passphrase",
        "--library",
        library,
        "--passphrase-stdin",
    ];
    if json {
        arguments.insert(0, "--json");
    }
    device.run_with(&arguments, Some(input))
}

/// The bytes of `library`'s stored Master Key on `device`.
fn stored_master_key(device: &Device, library: &str) -> Vec<u8> {
    fs::read(device.library(library).join("master-key.cfmk"))
        .expect("the stored Master Key must be readable")
}

// DK-6: the change re-protects this device's stored Master Key and leaves the
// key itself alone, so the Recovery Code written out under the new Passphrase
// is the one `init` printed. DK-5: the old Passphrase opens nothing any more,
// and yields no code rather than a different one.
#[test]
fn a_changed_passphrase_opens_the_same_master_key_and_the_old_one_does_not() {
    let device = Device::new();
    let first = printed_code(&init_s3(&device, "rekeyed"));

    let changed = change_passphrase(
        &device,
        "rekeyed",
        &format!("{PASSPHRASE}\n{CHANGED_PASSPHRASE}"),
        false,
    );
    succeeded(&changed, "change-passphrase");
    let said = stderr(&changed);
    assert!(
        said.contains("changed on this device only"),
        "the change says where it stopped: {said:?}"
    );
    assert!(
        !said.contains(PASSPHRASE) && !said.contains(CHANGED_PASSPHRASE),
        "neither Passphrase is ever said back: {said:?}"
    );

    let reopened = device.run_with(
        &[
            "recovery-code",
            "--library",
            "rekeyed",
            "--passphrase-stdin",
        ],
        Some(CHANGED_PASSPHRASE),
    );
    succeeded(&reopened, "recovery-code under the new Passphrase");
    assert_eq!(printed_code(&reopened), first);

    let refused = device.run_with(
        &[
            "recovery-code",
            "--library",
            "rekeyed",
            "--passphrase-stdin",
        ],
        Some(PASSPHRASE),
    );
    assert_eq!(code(&refused), 1, "the old Passphrase must open nothing");
    assert!(
        !stdout(&refused).contains(RECOVERY_CODE_PREFIX),
        "nothing that looks like a code may be printed: {:?}",
        stdout(&refused)
    );
}

// DK-5: a wrong current Passphrase is refused by the stored form itself, and the
// file it guards is left exactly as it was.
#[test]
fn a_wrong_current_passphrase_changes_nothing() {
    let device = Device::new();
    init_s3(&device, "kept");
    let before = stored_master_key(&device, "kept");

    let refused = change_passphrase(
        &device,
        "kept",
        &format!("not the Passphrase\n{CHANGED_PASSPHRASE}"),
        true,
    );

    assert_eq!(code(&refused), 1, "{}", stderr(&refused));
    let answer: serde_json::Value =
        serde_json::from_str(stdout(&refused).trim()).expect("--json answers one object");
    assert_eq!(
        answer["error"]["kind"], "master_key_not_unlocked",
        "{answer}"
    );
    assert_eq!(stored_master_key(&device, "kept"), before);
}

// KD-9: a Master Key file coffret cannot read is refused before the Passphrase
// is checked, under a kind of its own and in words that never say the
// Passphrase is wrong — so nobody retypes a right one at it.
#[test]
fn a_malformed_master_key_file_is_not_told_as_a_wrong_passphrase() {
    let device = Device::new();
    init_s3(&device, "malformed");
    let mut bytes = stored_master_key(&device, "malformed");
    // The reserved byte of the fixed part (spec: KD-9).
    bytes[6] = 0x01;
    fs::write(device.library("malformed").join("master-key.cfmk"), &bytes)
        .expect("the stored Master Key must be writable");

    let refused = change_passphrase(
        &device,
        "malformed",
        &format!("{PASSPHRASE}\n{CHANGED_PASSPHRASE}"),
        true,
    );

    assert_eq!(code(&refused), 1, "{}", stderr(&refused));
    let answer: serde_json::Value =
        serde_json::from_str(stdout(&refused).trim()).expect("--json answers one object");
    assert_eq!(
        answer["error"]["kind"], "master_key_file_malformed",
        "{answer}"
    );
    let said = answer.to_string();
    assert!(
        said.contains("not one coffret can read") && !said.contains("may not be the one"),
        "{answer}"
    );
    assert_eq!(stored_master_key(&device, "malformed"), bytes);
}

// The new Passphrase is chosen the way `init` chooses one, so an empty line is
// refused as it is there: the stored form would otherwise protect the Master
// Key with nothing. Two differing entries at a prompt are the other refusal a
// choice makes; there is no terminal here to type them at, so that one is
// pinned where the two readings are compared, in `coffret-shell`, and its kind
// in the answer module's own cases.
#[test]
fn an_empty_new_passphrase_changes_nothing() {
    let device = Device::new();
    init_s3(&device, "unprotected-later");
    let before = stored_master_key(&device, "unprotected-later");

    let refused = change_passphrase(
        &device,
        "unprotected-later",
        &format!("{PASSPHRASE}\n"),
        true,
    );

    assert_eq!(code(&refused), 1, "{}", stderr(&refused));
    let answer: serde_json::Value =
        serde_json::from_str(stdout(&refused).trim()).expect("--json answers one object");
    assert_eq!(answer["error"]["kind"], "empty_passphrase", "{answer}");
    assert_eq!(stored_master_key(&device, "unprotected-later"), before);
}

// The change never opens Storage, so it needs no
// bucket that answers: a Library whose Storage cannot be reached at all still
// has its Passphrase changed.
#[test]
fn a_change_never_reaches_storage() {
    let device = Device::new();
    init_s3(&device, "offline");
    let settings = device.library("offline").join("settings.json");
    let kept = fs::read_to_string(&settings).expect("the settings must be readable");
    assert!(
        kept.contains(stub_endpoint()),
        "the settings name the bucket: {kept}"
    );
    // Port 9 is discard, which nothing on a test machine serves.
    let pointed_nowhere = kept.replace(stub_endpoint(), "http://127.0.0.1:9");
    fs::write(&settings, pointed_nowhere).expect("the settings must be writable");

    let changed = change_passphrase(
        &device,
        "offline",
        &format!("{PASSPHRASE}\n{CHANGED_PASSPHRASE}"),
        false,
    );
    succeeded(&changed, "change-passphrase with Storage out of reach");
}
