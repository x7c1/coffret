//! Why a join was refused, for a shell that says so in words of its own.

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
    /// The Library is on this device already.
    LibraryHere,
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
            Self::LibraryExists { .. } => JoinRefusal::LibraryHere,
            Self::Drive { cause } => of_drive(cause),
            _ => JoinRefusal::Other,
        }
    }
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
                joined(Error::NotALibraryFolder {
                    location: "holiday photos".to_owned(),
                    cause: None,
                }),
                JoinRefusal::NotALibraryFolder,
            ),
            (Error::NoStateDirectory, JoinRefusal::Other),
        ] {
            assert_eq!(error.join_refusal(), refusal, "{error:?}");
        }
    }
}
