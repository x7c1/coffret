use coffret_format::{RecoveryCode, StoredMasterKey};
use coffret_model::{lowercase_hex, LibraryId, Passphrase};
use coffret_usecase::LibraryKeys;
use tracing::info;
use zeroize::Zeroizing;

use super::drive_library::drive_library;
use super::library_of_place::library_of_prefix;
use super::located::Located;
use super::name_from_catalog::{name_from_catalog, ReadFromCatalog};
use super::s3_library::{resolved_provider, s3_library};
use super::{FoundOnStorage, JoinLibraryRequest, JoinedLibrary, JoinedProvider};
use crate::account_name::AccountName;
use crate::accounts::{Accounts, Choice, NewAccount};
use crate::device_settings::{DeviceSettings, ProviderSettings};
use crate::error::{CreationStep, Error, JoinedPlace, MismatchedLibrary, Result};
use crate::findings::Findings;
use crate::library_dir::LibraryDir;
use crate::library_files;
use crate::reach::Reach;
use crate::staging::{Flow, Staging};
use crate::staging_lock::StagingLock;
use crate::stored_master_key_file::StoredMasterKeyFile;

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
/// On Drive the Library is found from the Recovery Code where no folder is
/// given: every `coffret-<library id>` folder the account shows is a candidate,
/// and the one whose Keyring opens under the code's Master Key is the Library
/// (spec: FM-18, RV-3). A Library kept in S3 is always at the place given.
///
/// Where a place is given it is the only one looked at, and what is checked is
/// that it is one a Library's app folder could be: the Library ID is read back
/// out of its name, and somewhere whose name is not `coffret-<library id>` is
/// refused rather than recorded (spec: FM-18). So is one whose Keyring is there
/// and does not open under the code; one whose Keyring could not be read is not
/// refused for that, since it says nothing against the code (spec: KL-15), and
/// [`JoinedLibrary::code_opened`] says that the code was not established.
///
/// That much is a refusal because the name and the Keyring say which Library it
/// is. Whether the place holds a Library is a second question and a softer one,
/// and it is put to both providers: the flow asks Storage whether any head or
/// Index Snapshot is there — under the prefix on S3, in the app folder on Drive
/// — and says what it found in [`JoinedLibrary::found`]. Any of them rather than one named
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
/// One join or creation of a Library runs on a device at a time, whatever each
/// was given: a join started while another join or a [`create_library`] runs is
/// refused with [`Error::AnotherJoinRunning`], before either secret is asked
/// for.
///
/// [`create_library`]: fn@crate::create_library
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
    let named = validate_provider(&request.provider)?;
    // Before anything another join or creation may be building is looked at,
    // and declared before the staging, so that it is let go of after it however
    // this ends.
    let _one_at_a_time = StagingLock::take()?;
    let dir = match named {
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
            code_opened,
            new_account,
            findings,
        }) => publish(staging, settings, found, code_opened, new_account, findings),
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
/// Without a name the answer waits for the Master Key: which account has the
/// Library is asked of each one's Drive, and reaching an account's grant takes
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
/// Library until its name is known: the S3 prefix, the Drive folder's id, or
/// Google Drive where the Library is to be found there.
fn location(provider: &JoinedProvider) -> String {
    match provider {
        JoinedProvider::S3 { prefix, .. } => prefix.clone(),
        JoinedProvider::Drive {
            folder_id: Some(folder_id),
            ..
        } => folder_id.clone(),
        JoinedProvider::Drive {
            folder_id: None, ..
        } => JoinedPlace::GoogleDrive.to_string(),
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
        JoinedProvider::Drive {
            folder_id: Some(folder_id),
            ..
        } => JoinedPlace::DriveFolder {
            folder_id: folder_id.clone(),
        },
        JoinedProvider::Drive {
            folder_id: None, ..
        } => JoinedPlace::GoogleDrive,
    }
}

/// Where a join on Drive builds the Library before its ID is known: a
/// directory named after the folder's id, which the folder's name replaces
/// with the ID once it has been read (spec: FM-18).
///
/// Spelled in hex, because the id is whatever was typed and has to be one path
/// component whatever it holds; a second join of the same folder discards what
/// an interrupted first one left there, as a creation does. A join that is to
/// find the Library has no id to be named after, and is built under a word no
/// hex spells, so that it and a join given a folder never share a directory.
fn joining_folder(provider: &JoinedProvider) -> Result<LibraryDir> {
    let spelled = match provider {
        JoinedProvider::Drive {
            folder_id: None, ..
        } => "search".to_owned(),
        _ => location(provider)
            .bytes()
            .map(|byte| lowercase_hex::encode(&[byte]))
            .collect(),
    };
    Ok(LibraryDir::beside(&format!("joining-{spelled}"))?.called(location(provider)))
}

/// What the steps of a join leave to be published.
struct Built {
    settings: DeviceSettings,
    found: FoundOnStorage,
    code_opened: bool,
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

    let keys = LibraryKeys::derive(master_key, code.epoch());
    let Located {
        library_id,
        provider,
        found,
        code_opened,
        new_account,
        store,
    } = match (resolved, account) {
        (Some((provider, found)), _) => s3_library(reach, provider, found, &keys, staging).await?,
        (None, Some((accounts, choice))) => {
            drive_library(
                reach,
                request,
                staging,
                (master_key, &keys),
                (&accounts, choice, &passphrase),
                open_url,
            )
            .await?
        }
        (None, None) => unreachable!("a Drive Library resolves its account before a file exists"),
    };

    let settings = DeviceSettings::new(library_id, provider);
    library_files::write(staging, &settings, reach)?;
    let ReadFromCatalog { name, findings } =
        name_from_catalog(store, staging, &keys, &request.progress).await?;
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
        code_opened,
        new_account,
        findings,
    })
}

/// Moves the finished directory to the name the Library is known by: its ID.
fn publish(
    staging: Staging,
    settings: DeviceSettings,
    found: FoundOnStorage,
    code_opened: bool,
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
        code_opened,
        findings,
    })
}
