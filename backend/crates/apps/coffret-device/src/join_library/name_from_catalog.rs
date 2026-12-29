use std::sync::Arc;

use coffret_format::Error as FormatError;
use coffret_local_fs::UnixFs;
use coffret_model::{LibraryName, Redacted};
use coffret_sqlite_index::SqliteIndex;
use coffret_usecase::catch_up::{catch_up_catalog, CatchUpRequest};
use coffret_usecase::commit::CommitError;
use coffret_usecase::{Index, LibraryKeys, ObjectStore};
use tracing::warn;

use super::run::OPERATION;
use super::JoinProgress;
use crate::device_time::now;
use crate::error::{Error, Result};
use crate::findings::Findings;
use crate::staging::Staging;

/// What the catch-up a join ends with read of the Library.
pub(super) struct ReadFromCatalog {
    /// The Library's name, or `None` where the catch-up did not complete or
    /// the Library's catalog names none.
    pub(super) name: Option<LibraryName>,
    /// What the catch-up found that a person is to be told: the committed
    /// Keyring set its read found short (spec: KL-15).
    pub(super) findings: Findings,
}

/// The Library's name, read from the catalog the join replays into the staged
/// directory (spec: CK-9, FM-15), and what that catch-up found.
///
/// The name is `None` where the catch-up did not complete, or the Library's
/// catalog names none — one made before records carried a name, whose first
/// open by a device that held it before names it. A catch-up that did not
/// complete is recorded and not raised: the join has what it needs, and the
/// first open catches up again.
///
/// Save one refusal, which no later open gets past either: a Library written
/// before this build's format — a Journal record or the checkpoint the catch-up
/// would start from of a schema older than this build reads (spec: FM-15,
/// FM-16). That is raised, so the join answers what the Library is, and leaves
/// nothing on this device that could not be read.
pub(super) async fn name_from_catalog(
    store: Arc<dyn ObjectStore>,
    staging: &Staging,
    keys: &LibraryKeys,
    progress: &JoinProgress,
) -> Result<ReadFromCatalog> {
    let caught: Result<ReadFromCatalog> = async {
        let index = SqliteIndex::open(staging.staged().index_file())?;
        let outcome = catch_up_catalog(
            CatchUpRequest::new(store.as_ref(), &index, keys, &UnixFs::new(), now())
                .watched_by(progress),
        )
        .await?;
        Ok(ReadFromCatalog {
            name: index.library_name().await?,
            findings: Findings::from(&outcome),
        })
    }
    .await;
    match caught {
        Ok(read) => Ok(read),
        Err(refused) if predates_format(&refused) => Err(refused),
        Err(refused) => {
            warn!(
                operation = OPERATION,
                reason = %refused.redacted(),
                "the joined Library's catalog was not caught up; its name is read when it is \
                 first opened"
            );
            Ok(ReadFromCatalog {
                name: None,
                findings: Findings::default(),
            })
        }
    }
}

/// Whether `refused` is the catch-up's own refusal of a Journal record or a
/// checkpoint of a schema older than this build reads: a Library written before
/// this build's format.
fn predates_format(refused: &Error) -> bool {
    matches!(
        refused,
        Error::CatchUp { cause } if matches!(
            **cause,
            CommitError::Format(
                FormatError::UnsupportedJournalRecordSchema { .. }
                    | FormatError::UnsupportedIndexSnapshotSchema { .. }
            )
        )
    )
}

#[cfg(test)]
mod tests {
    use coffret_format::Error as FormatError;
    use coffret_usecase::commit::CommitError;

    use super::predates_format;
    use crate::error::Error;

    /// What a join's catch-up raises when it meets `cause`.
    fn caught(cause: CommitError) -> Error {
        Error::from(cause)
    }

    // FM-15, FM-16, RV-1: a Library whose records or whose checkpoint predate
    // this build's format is what a join is refused with, and a catch-up that
    // did not complete for any other reason leaves the join standing.
    #[test]
    fn only_a_library_predating_this_format_refuses_the_join() {
        assert!(predates_format(&caught(CommitError::Format(
            FormatError::UnsupportedIndexSnapshotSchema { schema: 5 }
        ))));
        assert!(predates_format(&caught(CommitError::Format(
            FormatError::UnsupportedJournalRecordSchema { schema: 2 }
        ))));
        assert!(!predates_format(&caught(CommitError::FirstHeadUnlisted)));
        assert!(!predates_format(&caught(CommitError::Format(
            FormatError::JournalRecordNeedsNewerBuild {
                generation: coffret_model::Generation::FIRST,
                required: 99,
                implemented: 6,
            }
        ))));
    }
}
