//! One join at a time on a device (spec: LA-50): a second is refused while the
//! first goes on, and nothing a first one left stands in the way of the next.

use std::time::Duration;

use coffret_format::RecoveryCode;
use coffret_model::Passphrase;
use zeroize::Zeroizing;

use super::{join_library, JoinLibraryRequest, JoinedLibrary, JoinedProvider};
use crate::error::{Error, JoinRefusal};
use crate::library_dir::{libraries_root, staging_lock_file, LibraryDir};
use crate::stored_master_key_file::StoredMasterKeyFile;
use crate::stub_drive::{decline, grant, StubDevice, StubDrive, StubFolder};
use crate::testing::{create_elsewhere, passphrase, CLIENT_ID, PASSPHRASE};
use crate::CreatedLibrary;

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

async fn join<G: Send>(
    created: &CreatedLibrary,
    open_url: impl FnOnce(&str) -> G + Send,
) -> crate::Result<JoinedLibrary> {
    join_library(
        request(None),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        passphrase,
        open_url,
    )
    .await
}

/// A device with nothing on it, over a Drive holding `libraries`.
fn a_device_over(libraries: &[&CreatedLibrary]) -> (tempfile::TempDir, StubDevice) {
    let state = tempfile::tempdir().expect("a temporary directory must be available");
    let device = StubDevice::under(state.path().to_path_buf());
    device.reaches(StubDrive::of(libraries.iter().enumerate().map(
        |(at, created)| StubFolder::holding(&format!("folder-{at}"), &created.settings),
    )));
    (state, device)
}

/// Asserts that this device holds `created` and nothing else, under the Master
/// Key its own Recovery Code carries.
fn holds_alone(created: &CreatedLibrary) {
    let here = LibraryDir::libraries().expect("the Libraries on this device list");
    let ids: Vec<_> = here.iter().map(|library| library.library_id).collect();
    assert_eq!(ids, [created.settings.library_id]);
    let dir = LibraryDir::of(created.settings.library_id).expect("the state directory is set");
    let unlocked = StoredMasterKeyFile::unlock(&dir, &Passphrase::from_bytes(PASSPHRASE.to_vec()))
        .expect("the Passphrase opens the stored form");
    assert_eq!(
        RecoveryCode::encode(unlocked.master_key, unlocked.epoch).as_str(),
        created.recovery_code.as_str()
    );
}

// The second is told so before it is asked for a secret, whatever it was given,
// and the first, which was waiting for its consent, ends with its own key.
#[tokio::test]
async fn a_second_join_is_refused_while_the_first_waits_for_its_consent() {
    let first = create_elsewhere("one-at-a-time-first").await;
    let second = create_elsewhere("one-at-a-time-second").await;
    let (_state, _device) = a_device_over(&[&first, &second]);

    let (asked, waiting) = tokio::sync::oneshot::channel();
    let first_join = join(&first, move |url| {
        asked.send(url.to_owned()).expect("the case is listening");
    });
    let second_join = async {
        let url = waiting.await.expect("the first join asks for a consent");
        for folder in [None, Some("folder-1")] {
            let refused = join_library(
                request(folder),
                || panic!("no Recovery Code may be asked for"),
                || panic!("no Passphrase may be asked for"),
                |_: &str| panic!("no consent may be asked for"),
            )
            .await
            .expect_err("another join is running");
            assert!(
                matches!(refused, Error::AnotherJoinRunning { by: Some(by) }
                    if by == std::process::id()),
                "{refused:?}"
            );
            assert_eq!(refused.join_refusal(), JoinRefusal::AnotherJoin);
        }
        grant(&url);
    };
    let (joined, ()) = tokio::join!(first_join, second_join);
    joined.expect("the first join was not disturbed");
    holds_alone(&first);

    // And the first no longer stands in the way of the second.
    join(&second, |_: &str| panic!("the account is here already"))
        .await
        .expect("the first has ended");
}

#[tokio::test]
async fn a_join_that_was_refused_or_let_go_of_lets_the_next_one_run() {
    let created = create_elsewhere("one-at-a-time-ended").await;
    let (_state, _device) = a_device_over(&[&created]);

    join(&created, decline).await.expect_err("it was declined");
    let ended = tokio::time::timeout(Duration::from_secs(5), join(&created, |_| ())).await;
    assert!(ended.is_err(), "nobody answered the consent: {ended:?}");

    join(&created, grant).await.expect("nothing holds the lock");
    holds_alone(&created);
}

// What a join that was killed leaves: a lock file nobody holds, and the
// directory it was building in.
#[tokio::test]
async fn what_an_interrupted_join_left_is_cleared_by_the_next() {
    let created = create_elsewhere("one-at-a-time-leftovers").await;
    let (_state, _device) = a_device_over(&[&created]);
    let left = libraries_root()
        .expect("the state directory is set")
        .join("joining-search.partial");
    std::fs::create_dir_all(&left).expect("the state directory is writable");
    std::fs::write(left.join("left-behind"), b"half a Library").expect("a file is written");
    std::fs::write(
        staging_lock_file().expect("the state directory is set"),
        b"1",
    )
    .expect("a file is written");

    let joined = join(&created, grant).await.expect("nobody holds the lock");
    assert!(!left.exists());
    assert!(!joined.path.join("left-behind").exists());
    holds_alone(&created);
}
