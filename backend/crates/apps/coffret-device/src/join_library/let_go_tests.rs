//! A join over a consent: let go of while the consent is waited for, refused
//! at it, and taken all the way to a Library that opens.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use coffret_model::Passphrase;
use zeroize::Zeroizing;

use super::{join_library, FoundOnStorage, JoinLibraryRequest, JoinedProvider};
use crate::error::JoinRefusal;
use crate::stub_drive::{decline, grant, StubDevice, StubFolder};
use crate::testing::{create_elsewhere, passphrase, CLIENT_ID};
use crate::{open_library, CreatedLibrary, LibraryRef};

const FOLDER_ID: &str = "a-stub-folder";

fn request() -> JoinLibraryRequest {
    JoinLibraryRequest {
        provider: JoinedProvider::Drive {
            folder_id: Some(FOLDER_ID.to_owned()),
            client_id: CLIENT_ID.to_owned(),
            client_secret: None,
            account: None,
        },
        referencing_passphrase: crate::ReferencingPassphrase::unasked(),
        progress: crate::JoinProgress::unwatched(),
    }
}

/// Joins `created` from the stub Drive's folder, with `open_url` told of the
/// consent.
async fn join<G: Send>(
    created: &CreatedLibrary,
    open_url: impl FnOnce(&str) -> G + Send,
) -> crate::Result<super::JoinedLibrary> {
    join_library(
        request(),
        || Ok(Zeroizing::new(created.recovery_code.to_grouped_string())),
        passphrase,
        open_url,
    )
    .await
}

/// Every Library, account and staging directory under `state`.
fn kept(state: &Path) -> Vec<String> {
    ["libraries", "accounts"]
        .iter()
        .filter_map(|kind| std::fs::read_dir(state.join(kind)).ok())
        .flatten()
        .map(|entry| {
            let entry = entry.expect("a directory entry reads");
            entry.file_name().to_string_lossy().into_owned()
        })
        .collect()
}

/// A device with nothing on it, and a Library another device keeps in the stub
/// Drive's folder.
async fn an_empty_device(name: &str) -> (tempfile::TempDir, StubDevice, CreatedLibrary) {
    // Before the device is the case's own: the Library is another's.
    let created = create_elsewhere(name).await;
    let state = tempfile::tempdir().expect("a temporary directory must be available");
    let device = StubDevice::under(state.path().to_path_buf());
    device.reaches(StubFolder::holding(FOLDER_ID, &created.settings));
    (state, device, created)
}

// A person who cancels ends the join at the wait it is in, with no line of it
// left to run. What it built goes with it, the account's half-made cache too,
// and nothing stands in the way of the next one, which opens as any does.
#[tokio::test]
async fn a_join_let_go_of_leaves_nothing_and_the_next_one_succeeds() {
    let (state, _device, created) = an_empty_device("let-go-of").await;

    let asked = AtomicBool::new(false);
    let ended = tokio::time::timeout(
        Duration::from_secs(5),
        join(&created, |_| asked.store(true, Ordering::SeqCst)),
    )
    .await;
    assert!(ended.is_err(), "nobody answered the consent: {ended:?}");
    assert!(asked.load(Ordering::SeqCst), "it was waiting for one");
    assert_eq!(kept(state.path()), Vec::<String>::new());

    let joined = join(&created, grant).await.expect("the next join succeeds");
    assert_eq!(joined.found, FoundOnStorage::TheLibrary);
    assert_eq!(joined.settings.name.as_deref(), Some("let-go-of"));
    open_library(&LibraryRef::Id(joined.settings.library_id), || {
        Ok(Passphrase::from_bytes(crate::testing::PASSPHRASE.to_vec()))
    })
    .await
    .expect("the Library opens over the same Drive");
}

#[tokio::test]
async fn a_join_refused_at_the_consent_leaves_nothing() {
    let (state, _device, created) = an_empty_device("consent-declined").await;
    let refused = join(&created, decline).await.expect_err("it was refused");
    assert_eq!(refused.join_refusal(), JoinRefusal::ConsentRefused);
    assert_eq!(kept(state.path()), Vec::<String>::new());
}

// What `open_url` hands back is held while the consent is waited for and no
// longer: a shell reads the wait's end off its drop.
#[tokio::test]
async fn what_the_consent_is_shown_with_is_let_go_of_once_it_is_answered() {
    struct Held(Arc<AtomicBool>);
    impl Drop for Held {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    let (_state, _device, created) = an_empty_device("held-while-waiting").await;
    let let_go = Arc::new(AtomicBool::new(false));
    let watched = Arc::clone(&let_go);
    let joining = join(&created, |url| {
        let url = url.to_owned();
        let still_held = Arc::clone(&let_go);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            assert!(!still_held.load(Ordering::SeqCst), "it is still waited for");
            grant(&url);
        });
        Held(let_go)
    });
    joining.await.expect("the join succeeds");
    assert!(watched.load(Ordering::SeqCst));
}

// A folder the account does not show is said to be one, and not a failure of
// Drive's.
#[tokio::test]
async fn a_folder_nobody_holds_is_said_to_be_missing() {
    let (state, device, created) = an_empty_device("folder-missing").await;
    device.reaches(StubFolder::empty("another-folder", "another"));
    let refused = join(&created, grant).await.expect_err("it is not there");
    assert_eq!(refused.join_refusal(), JoinRefusal::FolderNotFound);
    assert_eq!(kept(state.path()), Vec::<String>::new());
}
