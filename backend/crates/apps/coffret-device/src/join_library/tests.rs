use std::fs;
use std::sync::Arc;

use coffret_format::RecoveryCode;
use coffret_model::{ControlObjectName, Generation, Passphrase};
use zeroize::Zeroizing;

use super::run::{library_of_folder_name, library_of_prefix};
use super::{
    join_library, join_library_through, FoundOnStorage, JoinLibraryRequest, JoinedLibrary,
    JoinedProvider,
};
use crate::device_settings::{DeviceSettings, ProviderSettings};
use crate::error::{CreationStep, Error};
use crate::library_dir::{isolated, LibraryDir};
use crate::reach::Reach;
use crate::stored_master_key_file::StoredMasterKeyFile;
use crate::testing::{
    consent, create_elsewhere, every_link, state_dir, unopenable_catalog, DriveStub, CLIENT_ID,
    PASSPHRASE,
};
use crate::LibraryRef;

/// The Passphrase the joining device chooses, which is deliberately not the one
/// the Library was created under: the stored form is per device (spec: KD-9),
/// and nothing about a join asks what another device's is.
const OWN_PASSPHRASE: &[u8] = b"a second device, a second passphrase";

/// A callback that fails the case if a Passphrase is ever asked for.
///
/// Every refusal here is one that needs no key, and asking for a Passphrase
/// before making it is the defect these cases exist to keep out.
fn unasked_passphrase() -> crate::error::Result<Passphrase> {
    panic!("no Passphrase may be asked for before a refusal that needs none")
}

fn unasked_recovery_code() -> crate::error::Result<Zeroizing<String>> {
    panic!("no Recovery Code may be asked for before a refusal that needs none")
}

/// What joining `prefix` asks for.
fn request(prefix: &str) -> JoinLibraryRequest {
    JoinLibraryRequest {
        provider: JoinedProvider::S3 {
            bucket: "photos".to_owned(),
            prefix: prefix.to_owned(),
            endpoint: Some(crate::testing::stub_bucket().to_owned()),
            region: Some("us-east-1".to_owned()),
            path_style: true,
        },
        referencing_passphrase: crate::ReferencingPassphrase::unasked(),
    }
}

/// The prefix a created Library recorded for itself.
fn prefix_of(settings: &DeviceSettings) -> String {
    let ProviderSettings::S3 { prefix, .. } = &settings.provider else {
        panic!("an S3 Library must be recorded as one");
    };
    prefix.clone()
}

/// Joins the Library at `prefix` with `code`, and hands back what it recorded.
async fn join(code: &RecoveryCode, prefix: &str) -> JoinedLibrary {
    join_library(
        request(prefix),
        || Ok(Zeroizing::new(code.to_grouped_string())),
        || Ok(Passphrase::from_bytes(OWN_PASSPHRASE.to_vec())),
        |_| panic!("an S3 Library asks nobody for consent"),
    )
    .await
    .expect("a Recovery Code and a bucket that answers are all a join needs")
}

// The whole of what a second device gets from a Recovery Code: the same Library,
// the same Master Key at the epoch the code was written at, and a directory of
// its own, named after the Library's ID, with its own Passphrase on it.
#[tokio::test]
async fn a_joined_library_holds_the_same_master_key_under_this_device_s_passphrase() {
    let created = create_elsewhere("first-device").await;
    let prefix = prefix_of(&created.settings);

    let joined = join(&created.recovery_code, &prefix).await;
    let dir = LibraryDir::of(created.settings.library_id).expect("the state directory is set");

    assert_eq!(joined.path, dir.path());
    assert_eq!(
        joined.path, created.path,
        "the directory is the Library's ID"
    );
    for path in [dir.settings_file(), dir.master_key_file(), dir.index_file()] {
        assert!(path.is_file(), "{} must be a file", path.display());
    }
    assert!(dir.spool_dir().is_dir());
    assert!(!dir.staging().path().exists());

    // FM-18: which Library this is comes out of the prefix that was entered, not
    // out of anything drawn here.
    assert_eq!(joined.settings.library_id, created.settings.library_id);
    assert_eq!(prefix_of(&joined.settings), prefix);

    // KD-9, KD-11: the key is the code's, at the code's epoch, under this
    // device's own Passphrase — and not under the one the Library was created
    // with.
    let unlocked =
        StoredMasterKeyFile::unlock(&dir, &Passphrase::from_bytes(OWN_PASSPHRASE.to_vec()))
            .expect("this device's own Passphrase must open its own stored form");
    assert_eq!(
        RecoveryCode::encode(unlocked.master_key, unlocked.epoch).as_str(),
        created.recovery_code.as_str()
    );
    assert!(
        StoredMasterKeyFile::unlock(&dir, &Passphrase::from_bytes(PASSPHRASE.to_vec())).is_err()
    );
}

// FM-15: the Library's name is its own, so a join is told none and reads the
// one it was created with from the catalog it replays — into the copy beside
// the Library and the list of the Libraries on this device.
#[tokio::test]
async fn a_joined_library_carries_the_name_it_was_created_with() {
    let created = create_elsewhere("named-by-its-creator").await;
    let joined = join(&created.recovery_code, &prefix_of(&created.settings)).await;

    assert_eq!(
        joined.settings.name.as_deref(),
        Some("named-by-its-creator")
    );
    let dir = LibraryDir::named_here("named-by-its-creator");
    assert_eq!(dir.path(), joined.path);
    assert_eq!(
        DeviceSettings::read(&dir)
            .expect("the settings this build wrote must read")
            .name
            .as_deref(),
        Some("named-by-its-creator")
    );
    assert!(LibraryDir::libraries()
        .expect("the Libraries on this device list")
        .iter()
        .any(|listed| listed.library_id == created.settings.library_id
            && listed.name.as_deref() == Some("named-by-its-creator")));
}

// A device joining a Library it already holds would draw a second directory
// over the first, so it is refused — and refused before a Passphrase is asked
// for, since the prefix names the Library's ID.
#[tokio::test]
async fn a_library_is_joined_once() {
    let created = create_elsewhere("joined-once").await;
    let prefix = prefix_of(&created.settings);
    join(&created.recovery_code, &prefix).await;

    let result = join_library(
        request(&prefix),
        unasked_recovery_code,
        unasked_passphrase,
        |_| (),
    )
    .await;
    assert!(
        matches!(&result, Err(Error::LibraryExists { library, .. }) if *library == crate::LibraryRef::named("joined-once")),
        "expected a second join of one Library to be refused, got {result:?}"
    );
}

// The Passphrase this device chooses arrives through a callback, so a refusal to
// give one is the caller's and travels whole. By then every refusal that needs
// no key has passed and a directory is open — and it is removed on the way out,
// which leaves the name free and the Library on Storage untouched.
#[tokio::test]
async fn a_passphrase_that_is_refused_joins_nothing() {
    let created = create_elsewhere("passphrase-asked").await;
    let prefix = prefix_of(&created.settings);
    let dir = LibraryDir::of(created.settings.library_id).expect("the state directory is set");

    let result = join_library(
        request(&prefix),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        || {
            Err(Error::PassphraseNotGiven {
                cause: "standard input ended before a Passphrase was given".into(),
            })
        },
        |_| (),
    )
    .await;

    assert!(
        matches!(&result, Err(Error::PassphraseNotGiven { .. })),
        "expected the caller's own refusal to travel whole, got {result:?}"
    );
    assert!(!dir.staging().path().exists());
    assert!(!dir.path().exists());
}

#[tokio::test]
async fn a_recovery_code_that_is_not_given_joins_nothing() {
    let created = create_elsewhere("recovery-code-asked").await;
    let prefix = prefix_of(&created.settings);
    let dir = LibraryDir::of(created.settings.library_id).expect("the state directory is set");

    let result = join_library(
        request(&prefix),
        || {
            Err(Error::RecoveryCodeNotGiven {
                cause: "standard input ended before a Recovery Code was given".into(),
            })
        },
        unasked_passphrase,
        |_| (),
    )
    .await;

    assert!(
        matches!(&result, Err(Error::RecoveryCodeNotGiven { .. })),
        "expected the caller's Recovery Code refusal to travel whole, got {result:?}"
    );
    assert!(!dir.staging().path().exists());
    assert!(!dir.path().exists());
}

// KD-11: a code with a mistyped character yields no Master Key rather than a
// different one, and the check it failed travels as the format crate named it.
#[tokio::test]
async fn a_code_that_is_not_one_is_refused_as_the_format_layer_refused_it() {
    let created = create_elsewhere("code-checked").await;
    let prefix = prefix_of(&created.settings);

    // One character changed for another the alphabet holds, which is exactly the
    // hand-copying mistake the checksum is there to catch.
    let mut typed = created.recovery_code.as_str().to_owned();
    let last = typed.pop().expect("a code is never empty");
    typed.push(if last == 'q' { 'p' } else { 'q' });
    let result = join_library(
        request(&prefix),
        || Ok(Zeroizing::new(typed)),
        unasked_passphrase,
        |_| (),
    )
    .await;

    assert!(
        matches!(
            &result,
            Err(Error::MalformedRecoveryCode {
                cause: coffret_format::Error::RecoveryCodeChecksumFailed
            })
        ),
        "expected the format layer's own refusal, got {result:?}"
    );
    assert!(!created.path.exists());
    assert!(!state_dir()
        .join("libraries")
        .join(format!("{}.partial", created.settings.library_id.to_hex()))
        .exists());
}

// FM-18: a Library's keys start at its own folder's name, so a prefix that does
// not end in one names somewhere else entirely — and recording it would point
// this device at a place nothing else is configured against.
#[tokio::test]
async fn a_prefix_that_is_not_a_library_s_own_is_refused() {
    let created = create_elsewhere("prefix-checked").await;
    let prefix = prefix_of(&created.settings);

    for (asked, what) in [
        // The base a Library was created under rather than the Library's own
        // prefix: it holds every Library kept at that location.
        ("archive/", "a base prefix"),
        // The right folder without the separator that puts the keys inside it.
        (
            prefix.trim_end_matches('/'),
            "a prefix with no trailing slash",
        ),
        // The right shape carrying something that is not a Library ID.
        ("archive/coffret-not-hex-at-all/", "a malformed Library ID"),
    ] {
        let result = join_library(
            request(asked),
            unasked_recovery_code,
            unasked_passphrase,
            |_| (),
        )
        .await;
        assert!(
            matches!(
                &result,
                Err(Error::NotALibraryFolder { location, .. }) if location == asked
            ),
            "expected {what} to be refused, got {result:?}"
        );
    }
    assert!(!created.path.exists());
}

// A prefix is a prefix like any other until something has been written under
// it, so the join says what it found there rather than deciding what it
// means. A Library created on a device holds its first head from the moment it
// exists (spec: CP-2, FM-13), so joining it finds the Library; a Library ID
// with a character wrong is a perfectly well-formed prefix that holds nothing,
// and is joined all the same, saying so — as is a Library an earlier build
// created and never synced, which this flow cannot tell from it.
#[tokio::test]
async fn a_created_library_is_found_and_a_prefix_holding_nothing_says_so() {
    let created = create_elsewhere("never-synced").await;
    let its_own = prefix_of(&created.settings);

    let fresh = join(&created.recovery_code, &its_own).await;
    assert_eq!(
        fresh.found,
        FoundOnStorage::TheLibrary,
        "a Library holds its first head from the moment it is created",
    );

    // The same shape with a Library ID that is not this Library's: well-formed,
    // so nothing refuses it, and empty.
    let mistyped = join(&created.recovery_code, "archive/coffret-0123456789abcdef/").await;
    assert_eq!(
        mistyped.found,
        FoundOnStorage::NothingYet,
        "a prefix that is not the Library's holds nothing",
    );
}

// The contents question, which both providers are asked and which neither
// answers by refusing. On S3 the prefix is asked whether it holds any head or
// Index Snapshot and on Drive the app folder is, and the one answer is read
// the same way: a Library an earlier build created and nobody synced holds
// nothing wherever it lives, and the person joining it is owed that word
// rather than an empty `fetch` to make sense of. A Drive folder whose name is
// beyond doubt is exactly the case this is for — the name decides which
// Library it is and says nothing at all about whether anything has been
// committed into it.
#[test]
fn a_place_without_any_head_or_snapshot_holds_nothing_of_the_library() {
    assert_eq!(FoundOnStorage::of(false), FoundOnStorage::NothingYet);
    assert_eq!(FoundOnStorage::of(true), FoundOnStorage::TheLibrary);
}

// The same rule the prefix is held to, on the one thing Drive has instead of a
// prefix: the folder's name is what says which Library it holds, so a folder
// called anything else is refused rather than recorded under an ID invented
// here (spec: FM-18).
#[test]
fn only_a_folder_named_after_a_library_names_one() {
    let named = library_of_folder_name("coffret-0123456789abcdef")
        .expect("a folder named after a Library names it");
    assert_eq!(named.to_hex(), "0123456789abcdef");

    for name in [
        "photos",
        "coffret",
        // The prefix and too few characters after it.
        "coffret-0123456789abcde",
        // Uppercase is a second spelling of one ID, which would name one folder
        // twice.
        "coffret-0123456789ABCDEF",
    ] {
        assert!(
            matches!(
                library_of_folder_name(name),
                Err(Error::NotALibraryFolder { .. })
            ),
            "{name:?} must not name a Library"
        );
    }
}

// A prefix is that same name as a key prefix, under whatever base the person
// chose — including no base at all.
#[test]
fn a_prefix_names_the_library_its_last_component_does() {
    for prefix in [
        "coffret-0123456789abcdef/",
        "archive/coffret-0123456789abcdef/",
        "photos/2026/coffret-0123456789abcdef/",
    ] {
        assert_eq!(
            library_of_prefix(prefix)
                .unwrap_or_else(|error| {
                    panic!("{prefix:?} names a Library: {}", every_link(&error))
                })
                .to_hex(),
            "0123456789abcdef"
        );
    }
}

/// The id the Drive a join case stands in for gave the Library's app folder.
const DRIVE_FOLDER_ID: &str = "stub-library-folder";

/// What joining the Drive folder [`DRIVE_FOLDER_ID`] asks for.
fn drive_request() -> JoinLibraryRequest {
    JoinLibraryRequest {
        provider: JoinedProvider::Drive {
            folder_id: DRIVE_FOLDER_ID.to_owned(),
            client_id: CLIENT_ID.to_owned(),
            client_secret: None,
            account: None,
        },
        referencing_passphrase: crate::ReferencingPassphrase::unasked(),
    }
}

// The join's catalog is the same file a creation's is, and a disk that will not
// hold it stops the join at that step with nothing left behind: no staging
// directory, and nothing under the name that the next command could open.
#[tokio::test]
async fn a_catalog_that_will_not_open_leaves_no_joined_library_behind() {
    let created = create_elsewhere("catalog-first").await;
    let prefix = prefix_of(&created.settings);
    let dir = LibraryDir::of(created.settings.library_id).expect("the state directory is set");

    let result = join_library_through(
        &Reach::this_device().opening_index_with(unopenable_catalog),
        request(&prefix),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        || Ok(Passphrase::from_bytes(OWN_PASSPHRASE.to_vec())),
        |_| panic!("an S3 Library asks nobody for consent"),
    )
    .await;

    let Err(Error::LibraryNotJoined { step, cause, .. }) = &result else {
        panic!("expected the join to stop at the catalog, got {result:?}");
    };
    assert!(matches!(step, CreationStep::Index), "stopped at {step:?}");
    assert!(
        matches!(**cause, Error::Index { .. }),
        "the catalog's own refusal travels as the cause: {cause:?}",
    );
    assert!(!dir.staging().path().exists());
    assert!(!dir.path().exists());
}

// A Drive Library joined end to end below the terminal: the consent, the grant,
// the folder's name read back for the Library it names, and the folder asked
// whether anything of the Library is in it (spec: SA-1, FM-18). Every call goes
// through the gateway's own request building, and none of it reaches Google.
#[tokio::test]
async fn a_drive_library_is_joined_from_its_folder_s_name() {
    let device = isolated::device();
    let created = create_elsewhere("drive-origin").await;
    let library_id = created.settings.library_id;
    let drive = DriveStub::holding(DRIVE_FOLDER_ID, &library_id.app_folder_name());

    let joined = join_library_through(
        &Reach::this_device().reaching_drive_through(Arc::clone(&drive) as _),
        drive_request(),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        || Ok(Passphrase::from_bytes(OWN_PASSPHRASE.to_vec())),
        consent,
    )
    .await
    .expect("a Recovery Code, a consent and the Library's folder are all a join needs");
    let dir = LibraryDir::find(&LibraryRef::Id(library_id)).expect("the joined Library is here");
    assert_eq!(dir.path(), joined.path);

    assert_eq!(
        joined.settings.library_id, library_id,
        "which Library this is comes out of the folder's name (spec: FM-18)",
    );
    assert!(matches!(joined.found, FoundOnStorage::TheLibrary));
    assert_eq!(
        joined.settings.provider,
        ProviderSettings::Drive {
            folder_id: DRIVE_FOLDER_ID.to_owned(),
            client_id: CLIENT_ID.to_owned(),
            client_secret: None,
            account: Some("default".to_owned()),
        },
    );
    assert!(
        device
            .path()
            .join("accounts/default/token-cache.cftc")
            .is_file(),
        "the grant is sealed into the account's directory (spec: SA-8)",
    );
    assert!(
        dir.account_envelope_file().is_file(),
        "and the envelope that opens it into the joined Library's",
    );
    let unlocked =
        StoredMasterKeyFile::unlock(&dir, &Passphrase::from_bytes(OWN_PASSPHRASE.to_vec()))
            .expect("this device's own Passphrase opens its own stored form");
    assert_eq!(
        RecoveryCode::encode(unlocked.master_key, unlocked.epoch).as_str(),
        created.recovery_code.as_str(),
    );

    // The code traded for the grant and the grant for an access token, then
    // the folder's name and the listing of it — and nothing written: a join
    // creates nothing on Storage.
    assert_eq!(
        drive.asked(),
        ["token", "token", "name", "list"],
        "{:?}",
        drive.calls(),
    );
}

/// Joins the Drive folder [`DRIVE_FOLDER_ID`] of a Library that holds
/// `objects` in it, under `name`, and says what the join found there.
async fn found_in_drive_folder(name: &str, objects: &[&str]) -> FoundOnStorage {
    let _device = isolated::device();
    let created = create_elsewhere(&format!("{name}-origin")).await;
    let drive = DriveStub::holding_objects(
        DRIVE_FOLDER_ID,
        &created.settings.library_id.app_folder_name(),
        objects,
    );

    join_library_through(
        &Reach::this_device().reaching_drive_through(drive),
        drive_request(),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        || Ok(Passphrase::from_bytes(OWN_PASSPHRASE.to_vec())),
        consent,
    )
    .await
    .expect("a Recovery Code, a consent and the Library's folder are all a join needs")
    .found
}

// A Library that has pruned past its first checkpoint no longer holds the head
// at generation 0 (spec: CK-4, CK-6), and still holds its Journal and every
// Entry it committed. The join asks whether any head or Snapshot survives, so
// it finds the Library rather than telling somebody it holds nothing.
#[tokio::test]
async fn a_library_whose_first_head_was_pruned_is_still_found() {
    let later = ControlObjectName::head(Generation::new(4).expect("4 is a generation"));
    let snapshot =
        ControlObjectName::index_snapshot(Generation::new(3).expect("3 is a generation"));
    let (later, snapshot) = (later.to_string(), snapshot.to_string());

    let found = found_in_drive_folder("pruned-on-drive", &[&snapshot, &later]).await;
    assert_eq!(found, FoundOnStorage::TheLibrary);
}

// A Library that lost every head holds the Snapshot that applied them — a
// source of its next commit slot (spec: CK-2). `prune` never takes the current
// head (spec: CK-4), but a head can go some other way, and the join still
// finds the Library by that Snapshot.
#[tokio::test]
async fn a_library_that_lost_every_head_is_found_by_its_snapshot() {
    let snapshot =
        ControlObjectName::index_snapshot(Generation::new(9).expect("9 is a generation"))
            .to_string();

    let found = found_in_drive_folder("snapshot-only-on-drive", &[&snapshot]).await;
    assert_eq!(found, FoundOnStorage::TheLibrary);
}

// And a folder holding neither — here only a Container, which is never read
// without a head or a Snapshot to say what it holds — holds nothing a join
// could read the Library from.
#[tokio::test]
async fn a_folder_holding_neither_a_head_nor_a_snapshot_holds_nothing_yet() {
    let found = found_in_drive_folder(
        "containers-only-on-drive",
        &["0123456789abcdef0123456789abcdef.cfrt"],
    )
    .await;
    assert_eq!(found, FoundOnStorage::NothingYet);
}

// A folder whose name is not a Library's is refused rather than recorded, and
// through Drive as through S3 the refusal leaves nothing on this device.
#[tokio::test]
async fn a_drive_folder_that_is_not_a_library_s_is_refused() {
    let device = isolated::device();
    let created = create_elsewhere("drive-misnamed-origin").await;
    let drive = DriveStub::holding(DRIVE_FOLDER_ID, "Holiday photos");

    let result = join_library_through(
        &Reach::this_device().reaching_drive_through(drive),
        drive_request(),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        || Ok(Passphrase::from_bytes(OWN_PASSPHRASE.to_vec())),
        consent,
    )
    .await;

    assert!(
        matches!(
            &result,
            Err(Error::LibraryNotJoined {
                step: CreationStep::AppFolderName,
                ..
            })
        ),
        "expected the folder's name to be refused, got {result:?}",
    );
    assert_eq!(
        fs::read_dir(device.path().join("libraries"))
            .map(|listing| listing.count())
            .unwrap_or(0),
        0,
        "nothing is left among the Libraries, staged or whole"
    );
}

// KL-15, KL-19: the catch-up a join ends with reads the committed Keyring once
// and keeps the envelopes it read, so no fetch after the join reads the set
// again. A replica it found missing is said in the join's own answer, then, and
// not only in the log.
#[tokio::test]
async fn a_keyring_found_short_by_the_join_s_catch_up_is_in_its_answer() {
    use coffret_model::ReplicaPosition;
    use coffret_usecase::device_state::{BatchId, DeviceTime, Mapping};
    use coffret_usecase::sync::{sync_folders, SyncRequest};
    use coffret_usecase::{InMemoryIndex, InMemoryStore, Index, LibraryKeys, ObjectStore};

    use crate::testing::local_fs;
    use crate::Finding;

    let created = create_elsewhere("short-keyring-on-join").await;
    let code = &created.recovery_code;
    let keys = LibraryKeys::derive(code.master_key(), code.epoch());

    // Another device commits one file to the in-memory store standing in
    // for the Library's Storage, so there is one live Keyring segment.
    let store = Arc::new(InMemoryStore::new(64));
    let folder = tempfile::tempdir().expect("a temporary directory must be available");
    fs::write(folder.path().join("a.jpg"), b"a page").expect("a temporary file is writable");
    let theirs = InMemoryIndex::new();
    theirs
        .set_mapping(Mapping::new(None, folder.path().to_path_buf()))
        .await
        .expect("a mapping is recorded");
    sync_folders(SyncRequest::new(
        store.as_ref(),
        &theirs,
        &keys,
        local_fs().as_ref(),
        local_fs().as_ref(),
        local_fs().as_ref(),
        local_fs().as_ref(),
        folder.path().join("spool"),
        BatchId::new("run-1"),
        DeviceTime::from_unix_seconds(1_700_000_000),
    ))
    .await
    .expect("the folder is carried into the Library");

    // And one replica of that segment missing from Storage.
    let segment = theirs
        .checkpoint()
        .await
        .expect("the catalog answers")
        .expect("the other device committed")
        .keyring()
        .segments()
        .last()
        .expect("a committed Library has a live segment")
        .clone();
    let replica = ControlObjectName::keyring_replica(
        segment.generation(),
        segment.set_digest(),
        ReplicaPosition::new(0, segment.replica_count()).expect("the first position is one"),
    )
    .expect("a committed digest names a replica");
    for object in store
        .objects_named(&replica.to_string())
        .await
        .expect("the store answers")
    {
        store
            .purge(&object.object_ref)
            .await
            .expect("a replica is purged");
    }

    let joined = join_library_through(
        &Reach::this_device().storing_into(store as Arc<dyn ObjectStore>),
        request(&prefix_of(&created.settings)),
        || Ok(Zeroizing::new(code.to_grouped_string())),
        || Ok(Passphrase::from_bytes(OWN_PASSPHRASE.to_vec())),
        |_| panic!("an S3 Library asks nobody for consent"),
    )
    .await
    .expect("a short Keyring does not stop a join");

    let short: Vec<&Finding> = joined
        .findings
        .iter()
        .filter(|finding| matches!(finding, Finding::ShortKeyring { .. }))
        .collect();
    assert!(
        matches!(
            short[..],
            [Finding::ShortKeyring { generation, lost: 1, .. }]
                if *generation == segment.generation()
        ),
        "the join says the set is short: {:?}",
        joined.findings,
    );
}

/// Checkpoints the Library at `prefix` with an Index Snapshot of its head in a
/// schema older than this build reads (spec: FM-16).
///
/// The Snapshot is the manifest this build would write for the Library — no
/// pieces, since a Library just created holds no Entry — with its `schema`
/// field set one below [`INDEX_SNAPSHOT_LOWEST_READ_SCHEMA`], so it stays just
/// below what this build reads as the format moves. Sealed under the Library's
/// own key, it opens like any checkpoint and is refused only for its schema.
///
/// [`INDEX_SNAPSHOT_LOWEST_READ_SCHEMA`]: coffret_format::INDEX_SNAPSHOT_LOWEST_READ_SCHEMA
async fn checkpoint_in_an_older_schema(code: &RecoveryCode, prefix: &str) {
    use ciborium::Value;
    use coffret_format::{
        encode_control_object, encode_index_snapshot_manifest, field_numbers, ControlEncodeRequest,
        ControlPayload, IndexSnapshotManifest, Purpose, PurposeKey,
        INDEX_SNAPSHOT_LOWEST_READ_SCHEMA,
    };
    use coffret_local_fs::UnixFs;
    use coffret_model::ControlObjectKind;
    use coffret_usecase::catch_up::{catch_up_catalog, CatchUpRequest};
    use coffret_usecase::{ByteStream, InMemoryIndex, Index, LibraryKeys};

    let store = crate::s3::store(
        "photos",
        prefix,
        Some(crate::testing::stub_bucket()),
        Some(crate::testing::REGION),
        true,
    )
    .await;
    let catalog = InMemoryIndex::new();
    catch_up_catalog(CatchUpRequest::new(
        store.as_ref(),
        &catalog,
        &LibraryKeys::derive(code.master_key(), code.epoch()),
        &UnixFs::new(),
        crate::device_time::now(),
    ))
    .await
    .expect("a Library just created is caught up from its first head");
    let content = catalog
        .snapshot()
        .await
        .expect("the caught-up catalog stands at the Library's head");
    let name = ControlObjectName::index_snapshot(content.checkpoint().head_generation());
    let manifest = IndexSnapshotManifest::new(content.checkpoint().clone(), Vec::new(), None)
        .expect("a manifest of no pieces lists them in order")
        .with_library_name(content.library_name().cloned());
    let current = encode_index_snapshot_manifest(&manifest).expect("a manifest encodes");

    let schema_field = field_numbers::INDEX_SNAPSHOT
        .number_of("schema")
        .expect("every payload states its schema");
    let older = INDEX_SNAPSHOT_LOWEST_READ_SCHEMA - 1;
    let body: Value =
        ciborium::from_reader(current.body.as_slice()).expect("a payload body is CBOR");
    let Value::Map(fields) = body else {
        panic!("a payload body is a map");
    };
    let fields: Vec<(Value, Value)> = fields
        .into_iter()
        .map(|(key, value)| {
            if key.as_integer() == Some(schema_field.into()) {
                (key, Value::from(older))
            } else {
                (key, value)
            }
        })
        .collect();
    let mut body = Vec::new();
    ciborium::into_writer(&Value::Map(fields), &mut body).expect("a map of values serializes");
    let payload = ControlPayload::new(current.master_key_epoch, body);

    let object = encode_control_object(&ControlEncodeRequest::new(
        &name,
        ControlObjectKind::IndexSnapshot,
        &PurposeKey::derive(code.master_key(), Purpose::ControlIndexSnapshot),
        &payload,
    ))
    .expect("sealing under the Library's own key must succeed");
    store
        .put(&name.to_string(), ByteStream::from(object.into_bytes()))
        .await
        .expect("the stub bucket stores what it is given");
}

// FM-16, CK-9: a join restores from the newest checkpoint, so a Library whose
// checkpoint is of a schema older than this build reads is refused with the
// format crate's error — the one the command line answers as
// `library_predates_format`, found by walking the error's sources as the
// command line does — and nothing of it is left on this device.
#[tokio::test]
async fn a_library_checkpointed_in_an_older_schema_is_refused_as_predating_the_format() {
    use coffret_format::INDEX_SNAPSHOT_LOWEST_READ_SCHEMA;

    let created = create_elsewhere("checkpointed-before-this-format").await;
    let prefix = prefix_of(&created.settings);
    checkpoint_in_an_older_schema(&created.recovery_code, &prefix).await;

    let result = join_library(
        request(&prefix),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        || Ok(Passphrase::from_bytes(OWN_PASSPHRASE.to_vec())),
        |_| panic!("an S3 Library asks nobody for consent"),
    )
    .await;

    let refused = match result {
        Ok(joined) => panic!("expected the join to be refused, it joined {joined:?}"),
        Err(refused) => refused,
    };
    let mut link: Option<&(dyn std::error::Error + 'static)> = Some(&refused);
    let mut schema = None;
    while let Some(current) = link {
        if let Some(coffret_format::Error::UnsupportedIndexSnapshotSchema { schema: found }) =
            current.downcast_ref()
        {
            schema = Some(*found);
        }
        link = current.source();
    }
    assert_eq!(
        schema,
        Some(INDEX_SNAPSHOT_LOWEST_READ_SCHEMA - 1),
        "expected the Snapshot's schema to be what refused the join: {}",
        every_link(&refused),
    );
    assert!(
        !created.path.exists(),
        "nothing of the Library is kept here"
    );
    assert!(!state_dir()
        .join("libraries")
        .join(format!("{}.partial", created.settings.library_id.to_hex()))
        .exists());
}
