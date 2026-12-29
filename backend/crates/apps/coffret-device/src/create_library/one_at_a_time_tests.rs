//! Creating a Library holds the same lock a join does (spec: LA-50): one of the
//! two runs on a device at a time, a creation is refused while a join goes on and
//! a join while a creation does, and a creation that ended, however it ended,
//! stands in the way of nothing.

use coffret_model::Passphrase;
use zeroize::Zeroizing;

use super::{create_library, create_library_through, CreateLibraryRequest, NewProvider};
use crate::error::{Error, JoinRefusal};
use crate::join_library::{join_library, JoinLibraryRequest, JoinedProvider};
use crate::library_dir::{isolated, libraries_root, LibraryDir};
use crate::reach::Reach;
use crate::staging_lock::StagingLock;
use crate::stub_drive::{grant, StubDevice, StubFolder};
use crate::testing::{create_elsewhere, passphrase, request, DriveStub, CLIENT_ID};
use crate::LibraryRef;

/// What a join over the stub Drive asks for, given no folder.
fn join_request() -> JoinLibraryRequest {
    JoinLibraryRequest {
        provider: JoinedProvider::Drive {
            folder_id: None,
            client_id: CLIENT_ID.to_owned(),
            client_secret: None,
            account: None,
        },
        referencing_passphrase: crate::ReferencingPassphrase::unasked(),
        progress: crate::JoinProgress::unwatched(),
    }
}

/// What creating a Drive Library called `name` asks for.
fn drive_request(name: &str) -> CreateLibraryRequest {
    CreateLibraryRequest {
        name: name.to_owned(),
        provider: NewProvider::Drive {
            parent: "stub-parent".to_owned(),
            client_id: CLIENT_ID.to_owned(),
            client_secret: None,
            account: None,
        },
        referencing_passphrase: crate::ReferencingPassphrase::unasked(),
    }
}

/// Asserts that `refused` is the refusal a flow earns while another in this
/// process holds the lock.
fn refused_for_another(refused: &Error) {
    assert!(
        matches!(refused, Error::AnotherJoinRunning { by: Some(by) }
            if *by == std::process::id()),
        "{refused:?}"
    );
    assert_eq!(refused.join_refusal(), JoinRefusal::AnotherJoin);
}

/// The names of the directories under `libraries`, sorted.
fn kept() -> Vec<String> {
    let Ok(listing) = std::fs::read_dir(libraries_root().expect("the state directory is set"))
    else {
        return Vec::new();
    };
    let mut names: Vec<String> = listing
        .map(|entry| {
            entry
                .expect("an entry reads")
                .file_name()
                .into_string()
                .expect("a case's names are Unicode")
        })
        .collect();
    names.sort();
    names
}

// A creation started while a join waits for its consent is told so before it
// asks for the Passphrase, and leaves what the join is building as it was: the
// join then ends with the Library it was joining.
#[tokio::test]
async fn a_creation_is_refused_while_a_join_waits_for_its_consent() {
    let joined = create_elsewhere("creation-during-join").await;
    let state = tempfile::tempdir().expect("a temporary directory must be available");
    let device = StubDevice::under(state.path().to_path_buf());
    device.reaches(StubFolder::holding("folder-0", &joined.settings));

    let (asked, waiting) = tokio::sync::oneshot::channel();
    let join = join_library(
        join_request(),
        || Ok(Zeroizing::new(joined.recovery_code.to_grouped_string())),
        passphrase,
        move |url: &str| {
            asked.send(url.to_owned()).expect("the case is listening");
        },
    );
    let create = async {
        let url = waiting.await.expect("the join asks for a consent");
        let building = kept();
        assert!(!building.is_empty(), "the join is building somewhere");

        for request in [
            request("created-meanwhile"),
            drive_request("created-meanwhile"),
        ] {
            let refused = create_library(
                request,
                || panic!("no Passphrase may be asked for"),
                |_| panic!("no consent may be asked for"),
            )
            .await
            .expect_err("a join is running");
            refused_for_another(&refused);
        }
        assert_eq!(kept(), building, "nothing of the join was touched");
        assert!(LibraryDir::find(&LibraryRef::named("created-meanwhile")).is_err());
        grant(&url);
    };
    let (outcome, ()) = tokio::join!(join, create);
    let outcome = outcome.expect("the join was not disturbed");
    assert_eq!(outcome.settings.library_id, joined.settings.library_id);

    // And the join no longer stands in the way of a creation.
    StagingLock::take().expect("the join has ended");
}

// A join started while a creation waits for its consent is told so before it
// asks for either secret, and the creation then ends with a Library of its own.
#[tokio::test]
async fn a_join_is_refused_while_a_creation_waits_for_its_consent() {
    let _device = isolated::device();
    let reach = Reach::this_device().reaching_drive_through(DriveStub::empty() as _);

    let (asked, waiting) = tokio::sync::oneshot::channel();
    let create = create_library_through(
        &reach,
        drive_request("joined-meanwhile"),
        passphrase,
        move |url: &str| {
            asked.send(url.to_owned()).expect("the case is listening");
        },
    );
    let join = async {
        let url = waiting.await.expect("the creation asks for a consent");
        let building = kept();
        assert!(!building.is_empty(), "the creation is building somewhere");

        for folder in [None, Some("folder-0")] {
            let mut request = join_request();
            if let JoinedProvider::Drive { folder_id, .. } = &mut request.provider {
                *folder_id = folder.map(str::to_owned);
            }
            let refused = join_library(
                request,
                || panic!("no Recovery Code may be asked for"),
                || panic!("no Passphrase may be asked for"),
                |_: &str| panic!("no consent may be asked for"),
            )
            .await
            .expect_err("a creation is running");
            refused_for_another(&refused);
        }
        assert_eq!(kept(), building, "nothing of the creation was touched");
        grant(&url);
    };
    let (created, ()) = tokio::join!(create, join);
    let created = created.expect("the creation was not disturbed");
    assert_eq!(
        LibraryDir::find(&LibraryRef::named("joined-meanwhile"))
            .expect("the Library is here")
            .path(),
        created.path
    );
}

// The lock goes with the creation that held it, whether it put a Library on the
// device or was refused after it took the lock.
#[tokio::test]
async fn a_creation_that_ended_lets_the_next_one_run() {
    let _device = isolated::device();

    create_library(
        request("ended-refused"),
        || {
            Err(Error::PassphraseNotGiven {
                cause: "standard input ended before a Passphrase was given".into(),
            })
        },
        |_| (),
    )
    .await
    .expect_err("no Passphrase was given");
    StagingLock::take().expect("a refused creation holds nothing");

    create_library(request("ended-created"), passphrase, |_| {
        panic!("an S3 Library asks nobody for consent")
    })
    .await
    .expect("nothing holds the lock");
    StagingLock::take().expect("a finished creation holds nothing");
}

// Any other flow's hold refuses a creation too, before the Passphrase, and
// creates nothing.
#[tokio::test]
async fn a_creation_is_refused_while_the_lock_is_held() {
    let _device = isolated::device();
    let held = StagingLock::take().expect("nothing holds the lock yet");

    let refused = create_library(
        request("refused-while-held"),
        || -> crate::error::Result<Passphrase> { panic!("no Passphrase may be asked for") },
        |_| panic!("no consent may be asked for"),
    )
    .await
    .expect_err("the lock is held");
    refused_for_another(&refused);
    assert!(kept().is_empty(), "nothing was staged");

    drop(held);
    create_library(request("refused-while-held"), passphrase, |_| {
        panic!("an S3 Library asks nobody for consent")
    })
    .await
    .expect("the lock was let go of");
}
