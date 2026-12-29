use std::sync::Arc;
use std::time::Duration;

use coffret_model::{LibraryId, Redacted};
use coffret_usecase::commit::{try_keyring, CommitError, KeyringTrial};
use coffret_usecase::{LibraryKeys, ObjectStore, RetryPolicy};
use google_drive_store::{
    list_app_folders, AccessTokens, AppFolder, DriveSettings, GoogleDrive, HttpTransport,
};
use tracing::{debug, info};

use super::library_of_place::library_of_folder_name;
use super::run::OPERATION;
use crate::error::{keyring_damaged, Error, Result};
use crate::reach::Reach;

/// Finds, among the folders one grant reaches, the Library `keys` open.
///
/// What a device holding nothing but the Recovery Code goes by (spec: FM-18): a
/// folder named as a Library's is a candidate, and the one taken is the one
/// whose Keyring authenticates under the code's Master Key. Neither its name,
/// nor its age, nor its being the only one is ever enough — it may be another
/// Library's, whose objects this code opens none of.
///
/// A folder that could not be read does not end the search, because another may
/// still open, and one that does is the answer whatever the others are. Only
/// where none does is the unread one what is reported, since it may be the
/// Library: one Storage did not hand over before one that is damaged, because
/// trying again may get past the first alone.
///
/// # Errors
///
/// - [`Error::Drive`] where the account's folders could not be listed
/// - [`Error::LibraryFolderUnread`] where no Keyring opened and one could not
///   be tried
/// - [`Error::NoLibraryOpens`] where there are Libraries' folders and none is
///   this code's
/// - [`Error::NoLibraryInAccount`] where there is no such folder at all
pub(super) async fn library_opened_by(
    reach: &Reach,
    transport: &Arc<dyn HttpTransport>,
    tokens: &Arc<dyn AccessTokens>,
    keys: &LibraryKeys,
) -> Result<AppFolder> {
    let folders = list_app_folders(Arc::clone(transport), Arc::clone(tokens)).await?;
    // Drive's own narrowing is loose, so a name is read for the whole of what a
    // Library's folder is called.
    let candidates: Vec<(LibraryId, AppFolder)> = folders
        .into_iter()
        .filter_map(|folder| Some((library_of_folder_name(&folder.name).ok()?, folder)))
        .collect();
    let tried = candidates.len();

    let mut unread: Option<CommitError> = None;
    for (library_id, folder) in candidates {
        let store = reach.library_store(Arc::new(GoogleDrive::new(
            Arc::clone(transport),
            Arc::clone(tokens),
            DriveSettings::new(&folder.id),
        )));
        match try_on(store.as_ref(), keys).await {
            KeyringTrial::Opens => {
                info!(
                    operation = OPERATION,
                    library = %library_id,
                    folders = tried,
                    "found the Library the Recovery Code opens"
                );
                return Ok(folder);
            }
            KeyringTrial::NoKeyring | KeyringTrial::AnotherKey => {}
            KeyringTrial::Undecided(cause) => {
                debug!(
                    operation = OPERATION,
                    library = %library_id,
                    reason = %cause.redacted(),
                    "a Library's Keyring could not be tried under the Recovery Code"
                );
                if unread
                    .as_ref()
                    .is_none_or(|kept| keyring_damaged(kept) && !keyring_damaged(&cause))
                {
                    unread = Some(cause);
                }
            }
        }
    }
    Err(match unread {
        Some(cause) => Error::LibraryFolderUnread {
            cause: Box::new(cause),
        },
        None if tried > 0 => Error::NoLibraryOpens,
        None => Error::NoLibraryInAccount,
    })
}

/// Refuses a Library whose Keyring is there and is not under `keys`.
///
/// For a place the person named, where nothing else would ever say that the
/// Recovery Code they entered is another Library's: everything a later open
/// reads would fail to authenticate, and look like damage.
///
/// Refused on that answer alone. A place holding no Keyring yet, and one whose
/// Keyring could not be read or is damaged, say nothing against the code, and
/// the join of a place somebody named goes on and reports what it met as it
/// always has (spec: KL-15). Hands back whether the code did open the Keyring.
pub(super) async fn refuse_another_library(
    store: &dyn ObjectStore,
    keys: &LibraryKeys,
) -> Result<bool> {
    match try_on(store, keys).await {
        KeyringTrial::AnotherKey => Err(Error::NotThisRecoveryCode),
        KeyringTrial::Undecided(cause) => {
            info!(
                operation = OPERATION,
                reason = %cause.redacted(),
                "the Library's Keyring could not be tried under the Recovery Code"
            );
            Ok(false)
        }
        KeyringTrial::NoKeyring => Ok(false),
        KeyringTrial::Opens => Ok(true),
    }
}

/// Tries the keys on one place, patient with Storage for a moment only.
///
/// A person is waiting on the answer, and a search asks it of every Library in
/// the account: with the patience of a commit, a connection that went down
/// would be waited for once per replica of each of them.
async fn try_on(store: &dyn ObjectStore, keys: &LibraryKeys) -> KeyringTrial {
    let retry = RetryPolicy::default()
        .with_attempts(3)
        .with_wait_ceiling(Duration::from_secs(5));
    try_keyring(store, keys.control(), &retry).await
}
