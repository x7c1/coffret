//! Why a join was refused, for a shell that says so in words of its own.

use coffret_usecase::commit::{CommitError, UnusableReplica};
use coffret_usecase::Error as StorageError;
use google_drive_store::{AppFolderDefect, Error as DriveError};

use super::Error;

/// What a refused join comes down to for the person who asked for it.
///
/// [`Error`]'s own sentences are written for a terminal: they name the folder,
/// the step, and whatever Drive answered, one cause under another. A shell with
/// one line to say it in needs to know which of a handful of things went wrong,
/// and the ones only the Drive gateway's vocabulary tells apart are read here,
/// where that vocabulary is already spoken. Nothing in it names a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinRefusal {
    /// What was entered is not a Recovery Code.
    MalformedRecoveryCode,
    /// The person refused the consent, or the provider refused it for them.
    ConsentRefused,
    /// Nobody answered the consent before its wait ended.
    ConsentTimedOut,
    /// The consent was given, and what it granted is not the access coffret
    /// asked for (spec: SA-6).
    WrongGrant,
    /// The OAuth client has a client secret, and none was given.
    ClientSecretNeeded,
    /// The provider refused the OAuth client, or the code it was given.
    ClientRefused,
    /// No call reached the provider.
    Unreachable,
    /// The account consented to does not show the folder to coffret: it is not
    /// there, or coffret did not make it with this OAuth client.
    FolderNotFound,
    /// The folder is there and is not a Library's (spec: FM-18).
    NotALibraryFolder,
    /// The Library in the folder that was given does not open with the Recovery
    /// Code: it is another Library's, or an old one.
    NotThisRecoveryCode,
    /// The account shows Libraries, and the Recovery Code opens none of them.
    NoLibraryOpens,
    /// The account shows the OAuth client no Library.
    NoLibraryInAccount,
    /// The Recovery Code opened no Library, and one the account shows could not
    /// be read, so it may be the one.
    LibraryUnread,
    /// The Recovery Code opened no Library, and one whose Keyring is damaged or
    /// lost may be the one it is for.
    KeyringDamaged,
    /// The Library is on this device already.
    LibraryHere,
    /// Another join, or the creation of a Library, is running on this device.
    AnotherJoin,
    /// Anything else, which the log says more about.
    Other,
}

impl Error {
    /// What this error, returned by a join, comes down to.
    pub fn join_refusal(&self) -> JoinRefusal {
        match self {
            Self::LibraryNotJoined { cause, .. } => cause.join_refusal(),
            Self::MalformedRecoveryCode { .. } => JoinRefusal::MalformedRecoveryCode,
            Self::NotALibraryFolder { .. } => JoinRefusal::NotALibraryFolder,
            Self::NotThisRecoveryCode => JoinRefusal::NotThisRecoveryCode,
            Self::NoLibraryOpens | Self::NoAccountHoldsLibrary => JoinRefusal::NoLibraryOpens,
            Self::NoLibraryInAccount => JoinRefusal::NoLibraryInAccount,
            Self::LibraryFolderUnread { cause } if keyring_damaged(cause) => {
                JoinRefusal::KeyringDamaged
            }
            Self::LibraryFolderUnread { .. } => JoinRefusal::LibraryUnread,
            Self::LibraryExists { .. } => JoinRefusal::LibraryHere,
            Self::AnotherJoinRunning { .. } => JoinRefusal::AnotherJoin,
            Self::Drive { cause } => of_drive(cause),
            _ => JoinRefusal::Other,
        }
    }
}

/// Whether what kept a Keyring from being tried is the Keyring itself.
///
/// Bytes that arrived and are not a Keyring's, and replicas that are gone, are
/// damage, which no second attempt gets past; anything else that kept one from
/// being tried is Storage not having handed it over.
pub(crate) fn keyring_damaged(cause: &CommitError) -> bool {
    matches!(
        cause,
        CommitError::KeyringUnreadable {
            cause: UnusableReplica::Unreadable(_) | UnusableReplica::Absent,
            ..
        }
    )
}

/// What an error of the Drive gateway comes down to.
fn of_drive(error: &DriveError) -> JoinRefusal {
    match error {
        DriveError::ProviderRefusedAuthorization { .. } => JoinRefusal::ConsentRefused,
        DriveError::RedirectTimedOut { .. } => JoinRefusal::ConsentTimedOut,
        DriveError::GrantNotDriveFileAlone { .. } | DriveError::GrantWithoutRefreshToken => {
            JoinRefusal::WrongGrant
        }
        DriveError::CodeExchangeWithoutSecret { .. } => JoinRefusal::ClientSecretNeeded,
        DriveError::TokenEndpoint { .. } => JoinRefusal::ClientRefused,
        DriveError::Transport(_) => JoinRefusal::Unreachable,
        DriveError::AppFolderUnreadable { cause, .. }
        | DriveError::LibraryObjectUnreadable { cause, .. } => match cause {
            AppFolderDefect::Call(
                StorageError::NotFound { .. } | StorageError::PermissionDenied { .. },
            ) => JoinRefusal::FolderNotFound,
            AppFolderDefect::Call(
                StorageError::Transport { .. }
                | StorageError::Timeout { .. }
                | StorageError::ServiceUnavailable { .. },
            ) => JoinRefusal::Unreachable,
            _ => JoinRefusal::Other,
        },
        DriveError::AppFoldersNotListed {
            cause:
                AppFolderDefect::Call(
                    StorageError::Transport { .. }
                    | StorageError::Timeout { .. }
                    | StorageError::ServiceUnavailable { .. },
                ),
        } => JoinRefusal::Unreachable,
        _ => JoinRefusal::Other,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::error::{CreationStep, JoinedPlace};

    /// `cause` as a join reports it, under the step and the place it was at.
    fn joined(cause: Error) -> Error {
        Error::LibraryNotJoined {
            place: JoinedPlace::DriveFolder {
                folder_id: "a-folder".to_owned(),
            },
            step: CreationStep::Authorization,
            cause: Box::new(cause),
        }
    }

    fn drive(cause: DriveError) -> Error {
        joined(Error::Drive {
            cause: Box::new(cause),
        })
    }

    #[test]
    fn each_failure_is_read_through_the_join_that_carries_it() {
        for (error, refusal) in [
            (
                drive(DriveError::ProviderRefusedAuthorization {
                    refusal: "access_denied".to_owned(),
                }),
                JoinRefusal::ConsentRefused,
            ),
            (
                drive(DriveError::RedirectTimedOut {
                    after: Duration::from_secs(300),
                }),
                JoinRefusal::ConsentTimedOut,
            ),
            (
                drive(DriveError::CodeExchangeWithoutSecret {
                    status: 400,
                    detail: "client_secret is missing.".to_owned(),
                }),
                JoinRefusal::ClientSecretNeeded,
            ),
            (
                drive(DriveError::TokenEndpoint {
                    status: 401,
                    detail: "invalid_client".to_owned(),
                }),
                JoinRefusal::ClientRefused,
            ),
            (
                drive(DriveError::GrantWithoutRefreshToken),
                JoinRefusal::WrongGrant,
            ),
            (
                drive(DriveError::AppFolderUnreadable {
                    folder_id: "a-folder".to_owned(),
                    cause: AppFolderDefect::Nameless,
                }),
                JoinRefusal::Other,
            ),
            (
                drive(DriveError::AppFoldersNotListed {
                    cause: AppFolderDefect::Call(StorageError::Timeout {
                        detail: "no answer".to_owned(),
                        source: None,
                    }),
                }),
                JoinRefusal::Unreachable,
            ),
            // Refused of the listing, which names no folder to be missing.
            (
                drive(DriveError::AppFoldersNotListed {
                    cause: AppFolderDefect::Call(StorageError::PermissionDenied {
                        detail: "no".to_owned(),
                        source: None,
                    }),
                }),
                JoinRefusal::Other,
            ),
            (
                joined(Error::NotALibraryFolder {
                    location: "holiday photos".to_owned(),
                    cause: None,
                }),
                JoinRefusal::NotALibraryFolder,
            ),
            (
                Error::AnotherJoinRunning { by: None },
                JoinRefusal::AnotherJoin,
            ),
            (Error::NoStateDirectory, JoinRefusal::Other),
        ] {
            assert_eq!(error.join_refusal(), refusal, "{error:?}");
        }
    }
}
