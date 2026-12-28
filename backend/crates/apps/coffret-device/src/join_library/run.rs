use std::sync::Arc;

use coffret_format::{RecoveryCode, StoredMasterKey};
use coffret_model::{lowercase_hex, LibraryId, MasterKey, Passphrase};
use coffret_usecase::{LibraryKeys, ObjectStore};
use google_drive_store::{
    check_any_head_or_snapshot, read_app_folder_name, DriveSettings, GoogleDrive,
};
use tracing::info;
use zeroize::Zeroizing;

use super::name_from_catalog::{name_from_catalog, ReadFromCatalog};
use super::{FoundOnStorage, JoinLibraryRequest, JoinedLibrary, JoinedProvider};
use crate::account_envelope::AccountEnvelope;
use crate::account_grant::{self, Bound};
use crate::account_name::AccountName;
use crate::accounts::{Accounts, Choice, NewAccount};
use crate::device_settings::{DeviceSettings, ProviderSettings};
use crate::error::{CreationStep, Error, JoinedPlace, MismatchedLibrary, Result};
use crate::findings::Findings;
use crate::library_dir::LibraryDir;
use crate::reach::Reach;
use crate::staging::{Flow, Staging};
use crate::stored_master_key_file::StoredMasterKeyFile;
use crate::{drive, library_files, s3};

/// What this call is recorded as.
pub(super) const OPERATION: &str = "join_library";

/// Takes up a Library another device created, from its Recovery Code.
///
/// The sibling of [`create_library`](crate::create_library), and the same five
/// things come out of it: a directory holding the Master Key under this device's
/// own Passphrase, a catalog, a spool, and a note of where the Library's Storage
/// is. Two things differ, and both follow from the Library already existing.
///
/// The Master Key is *entered* rather than drawn. It comes out of the Recovery
/// Code with the epoch it was written at, and that epoch is what the stored form
/// records: a code written before a rotation carries the key of the epoch it
/// belongs to, and claiming a later one would have this device deriving the
/// wrong keys for everything it read (spec: KD-11, KD-9).
///
/// And nothing is written to Storage. The app folder is already the Library's,
/// the Keyring and the Journal are already there, and this device's catalog is
/// caught up to the Library's head from them, once the Recovery Code has opened
/// the Master Key (spec: CK-9, RV-5). So a join that fails leaves nothing
/// anywhere but the staging directory it removes on the way out.
///
/// That catch-up is where the Library's name comes from: it is the Library's
/// own, kept in its catalog (spec: FM-15), so a join is told none and reads it
/// there, and the settings keep a copy of it for listing the Library before it
/// is unlocked. A catch-up that does not complete leaves the copy out and the
/// join standing — the first open catches up again and writes it — unless what
/// stopped it is a Library written before this build's format, which no open
/// reads either and which the join is refused with (spec: FM-15, FM-16). What
/// the catch-up found of the committed Keyring is in
/// [`JoinedLibrary::findings`] (spec: KL-15).
///
/// The directory the Library is kept in is named after its ID. A Library that
/// is already on this device is refused rather than joined a second time: on
/// S3 before either secret is asked for, since the prefix names the ID, and on
/// Drive once the folder's name has said which Library it is.
///
/// Where the Library lives is stated rather than searched for, and what is
/// checked is that the place given is one a Library's app folder could be: the
/// Library ID is read back out of its name, and somewhere whose name is not
/// `coffret-<library id>` is refused rather than recorded (spec: FM-18).
///
/// That much is a refusal because the name carries the identity. Whether the
/// place holds a Library is a second question and a softer one, and it is put
/// to both providers: the flow asks Storage whether any head or Index Snapshot
/// is there — under the prefix on S3, in the app folder on Drive — and says
/// what it found in [`JoinedLibrary::found`]. Any of them rather than one named
/// object, because which of them survive depends on what has been pruned (see
/// [`FoundOnStorage`]). A place holding nothing is not refused: a Library an
/// earlier build created and nobody synced holds nothing either — one created
/// now holds its first head from the start (spec: CP-2) — and the two are the
/// same answer from here. So a caller reports it instead, and somebody whose
/// Library is going to look empty hears why now rather than after a `fetch`
/// that says nothing and succeeds. Reading keeps the promise that a join
/// writes nothing.
///
/// The two questions stay apart on Drive, where both can be asked. The name
/// decides whether this is the Library's folder at all and refuses it if not;
/// the contents decide nothing and are only reported. A folder whose name is
/// beyond doubt says nothing whatever about whether anything has been committed
/// into it.
///
/// So an app folder a user has renamed — which FM-18 tells them not to do — is
/// outside what this call can take up. The Recovery Code carries no Library ID
/// (spec: KD-11), and nothing else here is told one, so the folder's name is
/// the only place it can be read from.
///
/// `open_url` is handed the consent page's URL where a consent is needed, and
/// what it hands back is held for exactly as long as the consent is waited for:
/// it is dropped once the wait is over, however it ended, so a caller showing
/// somebody where the join stands can tell the wait from the work after it. A
/// caller with nothing to tell hands back `()`.
///
/// A caller that lets go of the future ends the join where it stands, and
/// nothing of it is left on the device: the Library takes its name, and the
/// account its own, in one step with no wait in it.
pub async fn join_library<R, P, F, G>(
    request: JoinLibraryRequest,
    enter_recovery_code: R,
    enter_passphrase: P,
    open_url: F,
) -> Result<JoinedLibrary>
where
    R: FnOnce() -> Result<Zeroizing<String>> + Send,
    P: FnOnce() -> Result<Passphrase> + Send,
    F: FnOnce(&str) -> G + Send,
    G: Send,
{
    join_library_through(
        &Reach::this_device(),
        request,
        enter_recovery_code,
        enter_passphrase,
        open_url,
    )
    .await
}

/// [`join_library`], building its catalog and its Drive calls from `reach`.
///
/// The whole flow, which is what lets a case stand in for the two things it
/// reaches past this crate for and nothing else.
pub(crate) async fn join_library_through<R, P, F, G>(
    reach: &Reach,
    request: JoinLibraryRequest,
    enter_recovery_code: R,
    enter_passphrase: P,
    open_url: F,
) -> Result<JoinedLibrary>
where
    R: FnOnce() -> Result<Zeroizing<String>> + Send,
    P: FnOnce() -> Result<Passphrase> + Send,
    F: FnOnce(&str) -> G + Send,
    G: Send,
{
    // Validate what was typed outside the secret prompts first. In particular,
    // a malformed S3 prefix leaves both lines of a script's stdin unread, and
    // so does a Library already here.
    let dir = match validate_provider(&request.provider)? {
        Some(library_id) => Staging::vacant(library_id)?.called(location(&request.provider)),
        None => joining_folder(&request.provider)?,
    };
    let account = account_of(&request)?;
    let resolved = resolved_provider(&request.provider).await?;

    // What was entered lives no longer than the parse: the block ends it either
    // way, and what carries the Master Key from here on is the parsed code.
    let code = {
        let entered = enter_recovery_code()?;
        RecoveryCode::parse(&entered).map_err(|cause| Error::MalformedRecoveryCode { cause })?
    };

    let mut staging = Staging::begin(Flow::Joining(place(&request.provider)), dir)?;
    match build(
        reach,
        &request,
        &code,
        resolved,
        account,
        &mut staging,
        enter_passphrase,
        open_url,
    )
    .await
    {
        Ok(Built {
            settings,
            found,
            new_account,
            findings,
        }) => publish(staging, settings, found, new_account, findings),
        Err(failure) => {
            staging.discard();
            Err(failure)
        }
    }
}

/// Which account a joined Drive Library is to reference, as far as that can be
/// decided before either secret is read (spec: SA-8).
///
/// A name that is no account name, and an account the device holds consented
/// to through another client than the one named, are refusals that need no key.
/// Without a name the answer waits for the Master Key: which account holds the
/// folder is asked of each one's Drive, and reaching an account's grant takes
/// unlocking a Library that references it.
fn account_of(request: &JoinLibraryRequest) -> Result<Option<(Accounts, Option<Choice>)>> {
    let JoinedProvider::Drive {
        client_id, account, ..
    } = &request.provider
    else {
        return Ok(None);
    };
    let requested = account.as_deref().map(AccountName::parse).transpose()?;
    let accounts = Accounts::open()?;
    let choice = match requested {
        Some(name) => {
            let choice = accounts.choose(Some(name))?;
            if let Choice::Held(held) = &choice {
                Accounts::require_client(
                    held,
                    MismatchedLibrary::JoinedFrom(place(&request.provider)),
                    client_id,
                )?;
            }
            Some(choice)
        }
        None => None,
    };
    Ok(Some((accounts, choice)))
}

/// Refuses locally malformed provider locations before either secret is read,
/// and hands back the Library a location names where it names one without
/// asking Storage: an S3 prefix carries the ID (spec: FM-18).
fn validate_provider(provider: &JoinedProvider) -> Result<Option<LibraryId>> {
    match provider {
        JoinedProvider::S3 { prefix, .. } => library_of_prefix(prefix).map(Some),
        JoinedProvider::Drive { .. } => Ok(None),
    }
}

/// The place a join was given, as what is said about the join calls the
/// Library until its name is known: the S3 prefix, or the Drive folder's id.
fn location(provider: &JoinedProvider) -> String {
    match provider {
        JoinedProvider::S3 { prefix, .. } => prefix.clone(),
        JoinedProvider::Drive { folder_id, .. } => folder_id.clone(),
    }
}

/// The place a join was given, by what it is: what a failed join says it was
/// joining.
fn place(provider: &JoinedProvider) -> JoinedPlace {
    match provider {
        JoinedProvider::S3 { bucket, prefix, .. } => JoinedPlace::S3 {
            bucket: bucket.clone(),
            prefix: prefix.clone(),
        },
        JoinedProvider::Drive { folder_id, .. } => JoinedPlace::DriveFolder {
            folder_id: folder_id.clone(),
        },
    }
}

/// Where a join on Drive builds the Library before its ID is known: a
/// directory named after the folder's id, which the folder's name replaces
/// with the ID once it has been read (spec: FM-18).
///
/// Spelled in hex, because the id is whatever was typed and has to be one path
/// component whatever it holds; a second join of the same folder discards what
/// an interrupted first one left there, as a creation does.
fn joining_folder(provider: &JoinedProvider) -> Result<LibraryDir> {
    let folder = location(provider);
    let spelled: String = folder
        .bytes()
        .map(|byte| lowercase_hex::encode(&[byte]))
        .collect();
    Ok(LibraryDir::beside(&format!("joining-{spelled}"))?.called(folder))
}

/// Where the Library turns out to be, for a provider whose answer is knowable
/// before a grant exists, and what that place turned out to hold.
///
/// S3, and only S3: the prefix that was typed says which Library it is, and two
/// questions go to Storage — whether the bucket is there at all, and whether the
/// prefix holds any head or Index Snapshot of the Library. Drive is
/// asked the second of those too, but only in [`drive_folder`]: every call to
/// Drive needs a grant, and asking for one is a browser and a person.
///
/// Both questions are asked here, before either secret is read, because neither
/// needs one: nobody should type a Passphrase to be told their bucket does not
/// answer.
async fn resolved_provider(
    provider: &JoinedProvider,
) -> Result<Option<(ProviderSettings, FoundOnStorage)>> {
    let JoinedProvider::S3 {
        bucket,
        prefix,
        endpoint,
        region,
        path_style,
    } = provider
    else {
        return Ok(None);
    };

    let client = s3::client(endpoint.as_deref(), region.as_deref(), *path_style).await;
    s3::check_bucket(&client, bucket).await?;
    let found = s3::check_any_head_or_snapshot(&client, bucket, prefix).await?;

    Ok(Some((
        ProviderSettings::S3 {
            bucket: bucket.clone(),
            prefix: prefix.clone(),
            endpoint: endpoint.clone(),
            region: region.clone(),
            path_style: *path_style,
        },
        FoundOnStorage::of(found),
    )))
}

/// What the steps of a join leave to be published.
struct Built {
    settings: DeviceSettings,
    found: FoundOnStorage,
    new_account: Option<NewAccount>,
    /// What the catch-up the join ends with found (spec: KL-15).
    findings: Findings,
}

/// Runs the steps, in the one order they work in.
#[allow(clippy::too_many_arguments)]
async fn build<P, F, G>(
    reach: &Reach,
    request: &JoinLibraryRequest,
    code: &RecoveryCode,
    resolved: Option<(ProviderSettings, FoundOnStorage)>,
    account: Option<(Accounts, Option<Choice>)>,
    staging: &mut Staging,
    enter_passphrase: P,
    open_url: F,
) -> Result<Built>
where
    P: FnOnce() -> Result<Passphrase> + Send,
    F: FnOnce(&str) -> G + Send,
    G: Send,
{
    // The Master Key first, because the account-cache key envelope the Drive
    // step writes is sealed under a key derived from it (spec: SA-9). The epoch
    // is the code's own and never this build's idea of a first one.
    let key_step = |cause| staging.failed(CreationStep::StoredMasterKey, cause);
    let key_material = |cause| key_step(Error::KeyMaterial { cause });
    let passphrase = enter_passphrase()?;
    let master_key = code.master_key();
    let stored =
        StoredMasterKey::create(&passphrase, master_key, code.epoch()).map_err(key_material)?;
    StoredMasterKeyFile::write(staging.staged(), &stored).map_err(key_step)?;

    let (library_id, provider, found, new_account, store) = match (resolved, account) {
        (Some((provider, found)), _) => {
            let store = s3_store(&provider).await;
            (
                library_of_resolved(&provider)?,
                provider,
                found,
                None,
                store,
            )
        }
        (None, Some((accounts, choice))) => {
            drive_folder(
                reach,
                request,
                staging,
                master_key,
                (&accounts, choice, &passphrase),
                open_url,
            )
            .await?
        }
        (None, None) => unreachable!("a Drive Library resolves its account before a file exists"),
    };

    let settings = DeviceSettings::new(library_id, provider);
    library_files::write(staging, &settings, reach)?;
    let ReadFromCatalog { name, findings } = match store {
        Some(store) => {
            let keys = LibraryKeys::derive(master_key, code.epoch());
            name_from_catalog(reach.library_store(store), staging, &keys).await?
        }
        None => ReadFromCatalog {
            name: None,
            findings: Findings::default(),
        },
    };
    let settings = match name {
        Some(name) => {
            let settings = settings.named(Some(name.into_string()));
            settings
                .write(staging.staged())
                .map_err(|cause| staging.failed(CreationStep::Settings, cause))?;
            settings
        }
        None => settings,
    };
    Ok(Built {
        settings,
        found,
        new_account,
        findings,
    })
}

/// Reaches a grant that sees the folder that was named, reads which Library the
/// folder holds, and asks that folder whether anything of the Library is in it.
///
/// The grant is an account's (spec: SA-8). Without a name, each account the
/// device holds is tried and the one whose Drive lists the folder is taken, so
/// a second Library of an account costs no second consent; the person is asked
/// for one only when no account does, and the new account is called
/// [`AccountName::DEFAULT`] on a device that held none. On a device that held
/// some, it needs a name, and the join stops to ask for one rather than choose.
///
/// Two questions of one grant, in that order and never merged: the name decides
/// whether this folder is the Library's at all (spec: FM-18) and a folder that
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
async fn drive_folder<F, G>(
    reach: &Reach,
    request: &JoinLibraryRequest,
    staging: &mut Staging,
    master_key: &MasterKey,
    (accounts, choice, passphrase): (&Accounts, Option<Choice>, &Passphrase),
    open_url: F,
) -> Result<(
    LibraryId,
    ProviderSettings,
    FoundOnStorage,
    Option<NewAccount>,
    Option<Arc<dyn ObjectStore>>,
)>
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
    let transport = reach.drive_transport().map_err(authorization)?;
    let credentials = drive::credentials(client_id, client_secret.as_deref());

    let found = match choice {
        Some(_) => None,
        None => account_grant::search(
            &transport,
            accounts,
            passphrase,
            &request.referencing_passphrase,
            &credentials,
            folder_id,
        )
        .await
        .map_err(authorization)?,
    };
    let (bound, name): (Bound, Option<String>) = match (found, choice) {
        (Some((bound, name)), _) => (bound, Some(name)),
        (None, choice) => {
            let choice = match choice {
                Some(choice) => choice,
                None if accounts.count() == 0 => Choice::New(AccountName::default_name()),
                None => return Err(authorization(Error::NoAccountReachesFolder)),
            };
            let mut waited = None;
            let bound = account_grant::chosen(
                &transport,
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
            (bound, None)
        }
    };
    AccountEnvelope::write(staging.staged(), master_key, &bound.account, &bound.key)
        .map_err(|cause| staging.failed(CreationStep::AccountEnvelope, cause))?;

    let name = match name {
        Some(name) => name,
        None => read_app_folder_name(Arc::clone(&transport), Arc::clone(&bound.tokens), folder_id)
            .await
            .map_err(|cause| {
                staging.failed(
                    CreationStep::AppFolderName,
                    Error::Drive {
                        cause: Box::new(cause),
                    },
                )
            })?,
    };

    // The folder's name is the only thing that says which Library it holds, so a
    // folder called anything else is refused rather than recorded under a
    // Library ID invented here (spec: FM-18).
    let library_id = library_of_folder_name(&name)
        .map_err(|cause| staging.failed(CreationStep::AppFolderName, cause))?;
    // And a Library already on this device is not joined a second time.
    Staging::vacant(library_id)?;

    // And now the other question, which the name cannot answer however certain
    // it is: a Library an earlier build created and nobody synced holds nothing
    // in its own folder, and somebody joining one is owed that word rather than
    // an empty `fetch` they have to make sense of themselves.
    let found =
        check_any_head_or_snapshot(Arc::clone(&transport), Arc::clone(&bound.tokens), folder_id)
            .await
            .map_err(|cause| {
                staging.failed(
                    CreationStep::LibraryObject,
                    Error::Drive {
                        cause: Box::new(cause),
                    },
                )
            })?;

    let store: Arc<dyn ObjectStore> = Arc::new(GoogleDrive::new(
        transport,
        bound.tokens,
        DriveSettings::new(folder_id),
    ));
    Ok((
        library_id,
        ProviderSettings::Drive {
            folder_id: folder_id.clone(),
            client_id: client_id.clone(),
            client_secret: client_secret.clone(),
            account: Some(bound.account.as_str().to_owned()),
        },
        FoundOnStorage::of(found),
        bound.new_account,
        Some(store),
    ))
}

/// The store over an S3 Library's place, which the join replays its Journal
/// from.
async fn s3_store(provider: &ProviderSettings) -> Option<Arc<dyn ObjectStore>> {
    let ProviderSettings::S3 {
        bucket,
        prefix,
        endpoint,
        region,
        path_style,
    } = provider
    else {
        return None;
    };
    Some(
        s3::store(
            bucket,
            prefix,
            endpoint.as_deref(),
            region.as_deref(),
            *path_style,
        )
        .await,
    )
}

/// The Library a resolved provider's place names.
fn library_of_resolved(provider: &ProviderSettings) -> Result<LibraryId> {
    match provider {
        ProviderSettings::S3 { prefix, .. } => library_of_prefix(prefix),
        ProviderSettings::Drive { folder_id, .. } => {
            unreachable!("a Drive Library at {folder_id:?} resolves its place with a call")
        }
    }
}

/// The Library the app folder called `name` holds (spec: FM-18).
pub(super) fn library_of_folder_name(name: &str) -> Result<LibraryId> {
    library_in(name).map_err(|cause| Error::NotALibraryFolder {
        location: name.to_owned(),
        cause,
    })
}

/// The Library a folder name spells, or why it spells none.
///
/// The cause without the location, so that the caller reporting a prefix and
/// the caller reporting a folder name each name what was actually handed over.
/// Apart from them rather than unwrapped from a refusal afterwards: a name is
/// refused as one thing and one thing only, and a `match` over that would carry
/// an arm nothing can ever reach.
fn library_in(name: &str) -> std::result::Result<LibraryId, Option<coffret_model::Error>> {
    let hex = name
        .strip_prefix(LibraryId::APP_FOLDER_PREFIX)
        .ok_or(None)?;
    LibraryId::from_hex(hex).map_err(Some)
}

/// The Library the key prefix `prefix` holds (spec: FM-18).
///
/// The prefix is the app folder's name as a key prefix, so it is the folder name
/// with a `/` after it — and the `/` is required rather than forgiven: a prefix
/// without it names keys starting with the folder's name rather than keys inside
/// it, which is a different place and one nothing else would look in.
pub(super) fn library_of_prefix(prefix: &str) -> Result<LibraryId> {
    let not_one = |cause| Error::NotALibraryFolder {
        location: prefix.to_owned(),
        cause,
    };

    let folder = prefix.strip_suffix('/').ok_or_else(|| not_one(None))?;
    let name = folder.rsplit('/').next().unwrap_or(folder);
    // Reported against what was typed rather than against the tail of it: the
    // person handed over a prefix, and that is what has to be corrected.
    library_in(name).map_err(not_one)
}

/// Moves the finished directory to the name the Library is known by: its ID.
fn publish(
    staging: Staging,
    settings: DeviceSettings,
    found: FoundOnStorage,
    new_account: Option<NewAccount>,
    findings: Findings,
) -> Result<JoinedLibrary> {
    let dir = LibraryDir::of(settings.library_id)?;
    let path = staging.publish(&dir)?;
    // After the Library; see `NewAccount`.
    if let Some(account) = new_account {
        account.publish()?;
    }

    // Worth keeping for the life of the Library: this is the moment this device
    // became one of the devices holding it. The Library ID names it on Storage
    // and is not key material, and the epoch is the one the code carried.
    info!(
        operation = OPERATION,
        library = %settings.library_id,
        provider = settings.provider.kind(),
        // Whether Storage held anything of the Library, which is the question a
        // device reporting an empty Library afterwards sends somebody looking
        // for. A verdict and not a location: nothing of the prefix is in it.
        found = matches!(found, FoundOnStorage::TheLibrary),
        "joined a Library"
    );
    Ok(JoinedLibrary {
        settings,
        path,
        found,
        findings,
    })
}
