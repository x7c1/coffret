//! A join given no folder: the Library it takes among several, what it is
//! refused with where there is none to take, and what a given folder is held
//! to instead.

use std::path::Path;

use coffret_model::{ControlObjectName, LibraryId};
use zeroize::Zeroizing;

use super::{join_library, FoundOnStorage, JoinLibraryRequest, JoinedLibrary, JoinedProvider};
use crate::device_settings::ProviderSettings;
use crate::error::{Error, JoinRefusal};
use crate::stub_bucket::objects;
use crate::stub_drive::{grant, StubDevice, StubDrive, StubFolder};
use crate::testing::{create_elsewhere, every_link, passphrase, CLIENT_ID};
use crate::CreatedLibrary;

/// What a join asks for, of the folder `folder_id` or of the whole account.
fn request(folder_id: Option<&str>) -> JoinLibraryRequest {
    JoinLibraryRequest {
        provider: JoinedProvider::Drive {
            folder_id: folder_id.map(str::to_owned),
            client_id: CLIENT_ID.to_owned(),
            client_secret: None,
            account: None,
        },
        referencing_passphrase: crate::ReferencingPassphrase::unasked(),
        progress: crate::JoinProgress::unwatched(),
    }
}

/// Joins with the Recovery Code of `created`, consenting where asked to.
async fn join(created: &CreatedLibrary, folder_id: Option<&str>) -> crate::Result<JoinedLibrary> {
    join_library(
        request(folder_id),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        passphrase,
        grant,
    )
    .await
}

/// A device with nothing on it.
fn an_empty_device() -> (tempfile::TempDir, StubDevice) {
    let state = tempfile::tempdir().expect("a temporary directory must be available");
    let device = StubDevice::under(state.path().to_path_buf());
    (state, device)
}

/// Every Library, account and staging directory under `state`.
fn kept(state: &Path) -> usize {
    ["libraries", "accounts"]
        .iter()
        .filter_map(|kind| std::fs::read_dir(state.join(kind)).ok())
        .map(Iterator::count)
        .sum()
}

/// An app folder no Library was ever committed into.
fn an_empty_app_folder(id: &str) -> StubFolder {
    let library_id = LibraryId::from_hex("00112233445566ff").expect("sixteen hex characters");
    StubFolder::empty(id, &library_id.app_folder_name())
}

/// The id of the folder `joined` was taken from.
fn folder_of(joined: &JoinedLibrary) -> &str {
    let ProviderSettings::Drive { folder_id, .. } = &joined.settings.provider else {
        panic!("it was joined from Drive");
    };
    folder_id
}

/// Changes the last byte of every object of `created` whose name starts with
/// `prefix`.
fn damage(created: &CreatedLibrary, prefix: &str) {
    let ProviderSettings::S3 {
        bucket,
        prefix: library,
        ..
    } = &created.settings.provider
    else {
        panic!("it was created in the loopback bucket");
    };
    let under = format!("{bucket}/{library}{prefix}");
    let mut objects = objects().lock().expect("no case panics holding the bucket");
    let mut damaged = 0;
    for (_, bytes) in objects
        .iter_mut()
        .filter(|(key, _)| key.starts_with(&under))
    {
        *bytes.last_mut().expect("a control object is not empty") ^= 0xff;
        damaged += 1;
    }
    assert!(damaged > 0, "the Library has some under {prefix:?}");
}

// FM-18, RV-3: the Library is told by its Keyring alone, so it is taken
// wherever the listing has it, past folders that are other Libraries', nobody's
// yet, or no Library's at all.
#[tokio::test]
async fn the_library_whose_keyring_opens_is_taken_wherever_it_is_listed() {
    let wanted = create_elsewhere("search-wanted").await;
    let other = create_elsewhere("search-other").await;
    for place in 0..4 {
        for page_size in [1, 2, 100] {
            let mut folders = vec![
                StubFolder::holding("the-other", &other.settings),
                an_empty_app_folder("nothing-yet"),
                StubFolder::empty("photos", "coffret-photos"),
            ];
            folders.insert(place, StubFolder::holding("the-wanted", &wanted.settings));
            let (_state, device) = an_empty_device();
            device.reaches(StubDrive::of(folders).in_pages_of(page_size));

            let joined = join(&wanted, None)
                .await
                .unwrap_or_else(|error| panic!("{place}, {page_size}: {}", every_link(&error)));
            assert_eq!(folder_of(&joined), "the-wanted");
            assert_eq!(joined.settings.library_id, wanted.settings.library_id);
            assert_eq!(joined.settings.name.as_deref(), Some("search-wanted"));
            assert_eq!(joined.found, FoundOnStorage::TheLibrary);
        }
    }
}

// Each way of finding none is a sentence of its own, naming no folder and
// carrying nothing of the code, and leaves the device as it was.
#[tokio::test]
async fn finding_none_says_why_and_leaves_nothing() {
    let wanted = create_elsewhere("none-wanted").await;
    let other = create_elsewhere("none-other").await;
    let cases = [
        (
            "none opens",
            JoinRefusal::NoLibraryOpens,
            vec![
                StubFolder::holding("folder-one", &other.settings),
                an_empty_app_folder("folder-two"),
            ],
        ),
        (
            "nothing but a Library nobody wrote to",
            JoinRefusal::NoLibraryOpens,
            vec![an_empty_app_folder("folder-one")],
        ),
        ("no folder", JoinRefusal::NoLibraryInAccount, Vec::new()),
        (
            "no folder of a Library's",
            JoinRefusal::NoLibraryInAccount,
            vec![
                StubFolder::empty("folder-one", "coffret-photos"),
                // Named after the Library and holding it, and thrown away.
                StubFolder::holding("folder-two", &wanted.settings).in_the_trash(),
            ],
        ),
        (
            "one that could not be read",
            JoinRefusal::LibraryUnread,
            vec![
                StubFolder::holding("folder-one", &wanted.settings).withheld(),
                StubFolder::holding("folder-two", &other.settings),
            ],
        ),
    ];
    let mut sentences = Vec::new();
    for (case, refusal, folders) in cases {
        let (state, device) = an_empty_device();
        device.reaches(StubDrive::of(folders));
        let refused = join(&wanted, None).await.expect_err(case);

        assert_eq!(refused.join_refusal(), refusal, "{case}: {refused:?}");
        let said = every_link(&refused);
        for id in ["folder-one", "folder-two"] {
            assert!(!said.contains(id), "{case}: {said}");
        }
        let code = wanted.recovery_code.to_grouped_string();
        for group in code.split(|c: char| !c.is_ascii_alphanumeric()) {
            assert!(
                group.len() < 4 || !said.contains(group),
                "{case} repeats part of the Recovery Code"
            );
        }
        assert_eq!(kept(state.path()), 0, "{case}");
        sentences.push((refusal, said));
    }
    for (refusal, said) in &sentences {
        for (another, other) in &sentences {
            assert_eq!(refusal == another, said == other, "{said}\n{other}");
        }
    }
}

// One folder out of reach says nothing against another that opens.
#[tokio::test]
async fn a_folder_that_cannot_be_read_does_not_hide_the_library() {
    let wanted = create_elsewhere("past-unread-wanted").await;
    let other = create_elsewhere("past-unread-other").await;
    let (_state, device) = an_empty_device();
    device.reaches(StubDrive::of([
        StubFolder::holding("the-other", &other.settings).withheld(),
        StubFolder::holding("the-wanted", &wanted.settings),
    ]));
    let joined = join(&wanted, None).await.expect("the Library is there");
    assert_eq!(folder_of(&joined), "the-wanted");
}

// RV-7: every replica damaged is not a Keyring under another key, and is said
// to be damage, which trying again does not get past.
#[tokio::test]
async fn a_library_whose_keyring_is_damaged_is_not_told_as_another_s() {
    let wanted = create_elsewhere("damaged-keyring").await;
    damage(&wanted, ControlObjectName::KEYRING_REPLICA_NAME_PREFIX);

    let (state, device) = an_empty_device();
    device.reaches(StubFolder::holding("the-wanted", &wanted.settings));
    let refused = join(&wanted, None)
        .await
        .expect_err("no Keyring opens under the code");
    assert_eq!(refused.join_refusal(), JoinRefusal::KeyringDamaged);
    assert_eq!(kept(state.path()), 0);

    // The folder given, there is no doubt about which Library is meant.
    let joined = join(&wanted, Some("the-wanted"))
        .await
        .expect("a damaged Keyring says nothing against the code");
    assert!(!joined.code_opened);

    // Beside one Drive would not hand over, which trying again may get past.
    let other = create_elsewhere("beside-damaged").await;
    let (_state, device) = an_empty_device();
    device.reaches(StubDrive::of([
        StubFolder::holding("the-wanted", &wanted.settings),
        StubFolder::holding("the-other", &other.settings).withheld(),
    ]));
    let refused = join(&other, None).await.expect_err("it was withheld");
    assert_eq!(refused.join_refusal(), JoinRefusal::LibraryUnread);
}

#[tokio::test]
async fn a_join_given_a_folder_lists_nothing_across_the_account() {
    let wanted = create_elsewhere("given-wanted").await;
    let other = create_elsewhere("given-other").await;
    let drive = StubDrive::of([
        StubFolder::holding("the-other", &other.settings),
        StubFolder::holding("the-wanted", &wanted.settings),
    ]);
    let (_state, device) = an_empty_device();
    device.reaches(drive.clone());

    let joined = join(&wanted, Some("the-wanted"))
        .await
        .expect("the folder is the Library's");
    assert_eq!(folder_of(&joined), "the-wanted");
    assert!(joined.code_opened);
    assert!(!drive.calls().is_empty());
    assert!(!drive.listed_the_account(), "{:?}", drive.calls());
}

#[tokio::test]
async fn a_given_folder_is_refused_to_another_librarys_recovery_code() {
    let wanted = create_elsewhere("another-code-wanted").await;
    let other = create_elsewhere("another-code-other").await;
    let (state, device) = an_empty_device();
    device.reaches(StubDrive::of([
        StubFolder::holding("the-other", &other.settings),
        StubFolder::holding("the-wanted", &wanted.settings),
    ]));

    let refused = join(&wanted, Some("the-other"))
        .await
        .expect_err("the code opens nothing there");
    assert_eq!(refused.join_refusal(), JoinRefusal::NotThisRecoveryCode);
    assert_eq!(kept(state.path()), 0);
}

// RV-3: the same on S3, where the place is always given.
#[tokio::test]
async fn a_given_prefix_is_refused_to_another_librarys_recovery_code() {
    let wanted = create_elsewhere("another-code-s3-wanted").await;
    let other = create_elsewhere("another-code-s3-other").await;
    let ProviderSettings::S3 {
        bucket,
        prefix,
        endpoint,
        region,
        path_style,
    } = other.settings.provider
    else {
        panic!("it was created in the loopback bucket");
    };
    let (state, _device) = an_empty_device();
    let refused = join_library(
        JoinLibraryRequest {
            provider: JoinedProvider::S3 {
                bucket,
                prefix,
                endpoint,
                region,
                path_style,
            },
            referencing_passphrase: crate::ReferencingPassphrase::unasked(),
            progress: crate::JoinProgress::unwatched(),
        },
        || Ok(Zeroizing::new(wanted.recovery_code.to_grouped_string())),
        passphrase,
        |_: &str| panic!("S3 asks for no consent"),
    )
    .await
    .expect_err("the code opens nothing there");
    assert_eq!(refused.join_refusal(), JoinRefusal::NotThisRecoveryCode);
    assert_eq!(kept(state.path()), 0);
}

// A folder nobody has written to holds nothing to try the code on.
#[tokio::test]
async fn a_given_folder_holding_nothing_yet_is_joined_and_reported() {
    let wanted = create_elsewhere("holding-nothing").await;
    let (_state, device) = an_empty_device();
    device.reaches(an_empty_app_folder("nothing-yet"));
    let joined = join(&wanted, Some("nothing-yet"))
        .await
        .expect("an empty app folder is one a Library may start in");
    assert_eq!(joined.found, FoundOnStorage::NothingYet);
}

// SA-8: an account the device holds is looked through before anybody is asked
// for a consent, and a new account needs a name once there is one.
#[tokio::test]
async fn an_account_the_device_holds_is_searched_and_not_consented_to_again() {
    let first = create_elsewhere("held-first").await;
    let second = create_elsewhere("held-second").await;
    let elsewhere = create_elsewhere("held-elsewhere").await;
    let (state, device) = an_empty_device();
    let folders = [
        StubFolder::holding("the-first", &first.settings),
        StubFolder::holding("the-second", &second.settings),
    ];
    device.reaches(StubDrive::of(folders.clone()));
    join(&first, None).await.expect("the first join consents");

    let unasked = |created: &CreatedLibrary| {
        let code = created.recovery_code.to_grouped_string();
        join_library(
            request(None),
            move || Ok(Zeroizing::new(code)),
            passphrase,
            |_: &str| panic!("the account is held already"),
        )
    };
    let joined = unasked(&second).await.expect("the account has it too");
    assert_eq!(folder_of(&joined), "the-second");

    let before = kept(state.path());
    let here = unasked(&first).await.expect_err("it is on this device");
    assert_eq!(here.join_refusal(), JoinRefusal::LibraryHere);

    let refused = unasked(&elsewhere).await.expect_err("no account has it");
    assert!(
        matches!(&refused, Error::LibraryNotJoined { cause, .. }
            if matches!(**cause, Error::NoAccountHoldsLibrary)),
        "{refused:?}"
    );

    // Unless one of them could not be looked through, which is what is said.
    let [first_folder, _] = folders;
    device.reaches(first_folder.withheld());
    let refused = unasked(&second).await.expect_err("nothing could be read");
    assert_eq!(refused.join_refusal(), JoinRefusal::LibraryUnread);
    assert_eq!(kept(state.path()), before);
}
