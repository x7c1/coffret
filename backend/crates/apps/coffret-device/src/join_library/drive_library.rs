use std::sync::Arc;

use coffret_model::{MasterKey, Passphrase, Redacted};
use coffret_usecase::LibraryKeys;
use google_drive_store::{
    check_any_head_or_snapshot, read_app_folder_name, AppFolder, DriveSettings, GoogleDrive,
    HttpTransport,
};
use tracing::debug;

use super::library_of_place::library_of_folder_name;
use super::library_search::{library_opened_by, refuse_another_library};
use super::located::Located;
use super::run::OPERATION;
use super::{FoundOnStorage, JoinLibraryRequest, JoinedProvider};
use crate::account_envelope::AccountEnvelope;
use crate::account_grant::{self, Bound, HeldGrants};
use crate::account_name::AccountName;
use crate::accounts::{Accounts, Choice};
use crate::device_settings::ProviderSettings;
use crate::drive;
use crate::error::{CreationStep, Error, Result};
use crate::reach::Reach;
use crate::staging::Staging;

/// Reaches a grant that sees the Library, settles which folder is its, and asks
/// that folder whether anything of the Library is in it.
///
/// The grant is an account's (spec: SA-8). Without a name, each account the
/// device holds is tried and the one whose Drive has the Library is taken, so
/// a second Library of an account costs no second consent; the person is asked
/// for one only when no account does, and the new account is called
/// [`AccountName::DEFAULT`] on a device that held none. On a device that held
/// some, it needs a name, and the join stops to ask for one rather than choose.
///
/// What it is for an account to have the Library depends on what was given. A
/// folder is the Library's where the account's Drive shows it, and its name
/// says which Library (spec: FM-18). Without one, it is the folder whose Keyring
/// opens under the Recovery Code ([`library_opened_by`]).
///
/// Two questions of one folder, in that order and never merged: the name decides
/// whether this folder is a Library's at all (spec: FM-18) and a folder that
/// is not is refused, while what the contents turn out to be decides nothing and
/// is reported. The second is what the S3 half of this flow asks its prefix, and
/// asking it here too is what makes `join` one command rather than two that
/// answer differently depending on where the Library happens to live.
///
/// Not getting an answer at all is the other thing, and it ends the join: the
/// error goes through the staging, which is then discarded — and a new account
/// consented to for it goes with it, so the next attempt is another browser
/// consent. That is not a harsh reading of a soft question. The answer is soft
/// because either value is a Library somebody can go on using; the call is not,
/// because it is the same `files.list` the very next `fetch` makes, so a grant
/// that cannot answer it is a grant that cannot do the Library's work either,
/// and keeping it would only move the same failure to a place with less to say
/// about it.
pub(super) async fn drive_library<F, G>(
    reach: &Reach,
    request: &JoinLibraryRequest,
    staging: &mut Staging,
    (master_key, keys): (&MasterKey, &LibraryKeys),
    (accounts, choice, passphrase): (&Accounts, Option<Choice>, &Passphrase),
    open_url: F,
) -> Result<Located>
where
    F: FnOnce(&str) -> G + Send,
    G: Send,
{
    let JoinedProvider::Drive {
        folder_id,
        client_id,
        client_secret,
        ..
    } = &request.provider
    else {
        unreachable!("every provider but Drive resolves its place before a file is written");
    };

    let authorization = |cause| staging.failed(CreationStep::Authorization, cause);
    let wanted = Wanted {
        reach,
        transport: reach.drive_transport().map_err(authorization)?,
        folder_id: folder_id.as_deref(),
        keys,
    };
    let looking = |cause| staging.failed(wanted.step(), cause);
    let credentials = drive::credentials(client_id, client_secret.as_deref());

    // Why an account could not be looked through, which is reported in place of
    // saying that no account has the Library.
    let mut unanswered = None;
    let mut held = None;
    if choice.is_none() {
        let mut grants = HeldGrants::of(
            &wanted.transport,
            accounts,
            passphrase,
            &request.referencing_passphrase,
            &credentials,
        );
        while let Some(bound) = grants.next().map_err(authorization)? {
            match wanted.folder_of(&bound).await {
                Ok(folder) => {
                    held = Some((bound, folder));
                    break;
                }
                // The layer that met it records what Drive said; what is kept
                // here is that this account was passed over.
                Err(cause) => {
                    debug!(
                        operation = OPERATION,
                        reason = %cause.redacted(),
                        "an account this device holds does not have the Library a join is for"
                    );
                    if !matches!(cause, Error::NoLibraryOpens | Error::NoLibraryInAccount) {
                        unanswered.get_or_insert(cause);
                    }
                }
            }
        }
    }
    let (bound, folder) = match held {
        Some(held) => held,
        None => {
            let choice = match (choice, folder_id) {
                (Some(choice), _) => choice,
                (None, _) if accounts.count() == 0 => Choice::New(AccountName::default_name()),
                (None, Some(_)) => return Err(authorization(Error::NoAccountReachesFolder)),
                (None, None) => {
                    return Err(looking(unanswered.unwrap_or(Error::NoAccountHoldsLibrary)))
                }
            };
            let mut waited = None;
            let bound = account_grant::chosen(
                &wanted.transport,
                accounts,
                choice,
                passphrase,
                &request.referencing_passphrase,
                credentials,
                |url| waited = Some(open_url(url)),
            )
            .await;
            drop(waited);
            let bound = bound.map_err(authorization)?;
            let folder = wanted.folder_of(&bound).await.map_err(looking)?;
            (bound, folder)
        }
    };
    AccountEnvelope::write(staging.staged(), master_key, &bound.account, &bound.key)
        .map_err(|cause| staging.failed(CreationStep::AccountEnvelope, cause))?;

    // The folder's name is the only thing that says which Library it holds, so a
    // folder called anything else is refused rather than recorded under a
    // Library ID invented here (spec: FM-18).
    let library_id = library_of_folder_name(&folder.name)
        .map_err(|cause| staging.failed(CreationStep::AppFolderName, cause))?;
    // And a Library already on this device is not joined a second time.
    Staging::vacant(library_id)?;

    // And now the other question, which the name cannot answer however certain
    // it is: a Library an earlier build created and nobody synced holds nothing
    // in its own folder, and somebody joining one is owed that word rather than
    // an empty `fetch` they have to make sense of themselves.
    let found = check_any_head_or_snapshot(
        Arc::clone(&wanted.transport),
        Arc::clone(&bound.tokens),
        &folder.id,
    )
    .await
    .map_err(|cause| staging.failed(CreationStep::LibraryObject, cause.into()))?;

    let store = reach.library_store(Arc::new(GoogleDrive::new(
        wanted.transport,
        bound.tokens,
        DriveSettings::new(&folder.id),
    )));
    // A folder that was searched for was taken because it opened.
    let code_opened = match folder_id {
        Some(_) => refuse_another_library(store.as_ref(), keys)
            .await
            .map_err(|cause| staging.failed(CreationStep::KeyringTrial, cause))?,
        None => true,
    };
    Ok(Located {
        library_id,
        provider: ProviderSettings::Drive {
            folder_id: folder.id,
            client_id: client_id.clone(),
            client_secret: client_secret.clone(),
            account: Some(bound.account.as_str().to_owned()),
        },
        found: FoundOnStorage::of(found),
        code_opened,
        new_account: bound.new_account,
        store,
    })
}

/// What a join looks for in an account's Drive.
struct Wanted<'a> {
    reach: &'a Reach,
    transport: Arc<dyn HttpTransport>,
    /// The folder the person gave, where they gave one.
    folder_id: Option<&'a str>,
    keys: &'a LibraryKeys,
}

impl Wanted<'_> {
    /// The Library's folder, as the account behind `bound` has it.
    ///
    /// A folder that was given is looked at and no other: nothing is listed
    /// across the account.
    async fn folder_of(&self, bound: &Bound) -> Result<AppFolder> {
        match self.folder_id {
            Some(id) => {
                let name = read_app_folder_name(
                    Arc::clone(&self.transport),
                    Arc::clone(&bound.tokens),
                    id,
                )
                .await?;
                Ok(AppFolder {
                    id: id.to_owned(),
                    name,
                })
            }
            None => library_opened_by(self.reach, &self.transport, &bound.tokens, self.keys).await,
        }
    }

    /// The step [`folder_of`](Self::folder_of) is, for a join it ends.
    fn step(&self) -> CreationStep {
        match self.folder_id {
            Some(_) => CreationStep::AppFolderName,
            None => CreationStep::LibrarySearch,
        }
    }
}
