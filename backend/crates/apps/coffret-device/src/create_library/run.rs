use coffret_format::{generate_library_id, generate_master_key, RecoveryCode, StoredMasterKey};
use std::sync::Arc;

use coffret_model::{
    JournalRecord, LibraryId, LibraryName, MasterKey, MasterKeyEpoch, Passphrase, Redacted,
};
use coffret_sqlite_index::SqliteIndex;
use coffret_usecase::commit::{write_first_head, CommitPolicy, ControlKeys};
use coffret_usecase::{Index, IndexError, ObjectStore};
use google_drive_store::{create_app_folder, DriveSettings, GoogleDrive};
use tracing::{info, warn};

use super::{CreateLibraryRequest, CreatedLibrary, NewProvider};
use crate::account_envelope::AccountEnvelope;
use crate::account_grant;
use crate::account_name::AccountName;
use crate::accounts::{Accounts, Choice, NewAccount};
use crate::device_settings::{DeviceSettings, ProviderSettings};
use crate::error::{CreationStep, Error, MismatchedLibrary, Result};
use crate::library_dir::LibraryDir;
use crate::library_ref::{library_name, LibraryRef};
use crate::reach::Reach;
use crate::staging::{Flow, Staging};
use crate::staging_lock::StagingLock;
use crate::stored_master_key_file::StoredMasterKeyFile;
use crate::{drive, library_files, s3};

/// What this call is recorded as.
const OPERATION: &str = "create_library";

/// Creates a Library and hands back the one copy of its Master Key that leaves
/// this device.
///
/// The name the request gives is the Library's own, written into its first head
/// (spec: FM-15) and copied into the settings beside it; the directory the
/// Library is kept in is named after its ID. Another Library on this device may
/// carry the same name, and a caller naming either is then asked for its ID.
///
/// `enter_passphrase` is asked for the Passphrase the Master Key is to be stored
/// under, and it is a callback rather than a field of the request for one
/// reason: every refusal that needs no key is made before it is called. A name
/// nobody can read, a base prefix that does not end in `/`, a bucket that does
/// not answer — a person hears all of those without having chosen a Passphrase
/// twice first.
///
/// `open_url` is handed the consent URL where the provider needs a person at a
/// browser, and is never called otherwise. It is a callback for the same reason
/// the other one is: this crate has no terminal, and the same flow serves the
/// command line today and the explorer later.
///
/// On any failure the staging directory is removed, so the device is left
/// exactly as it was. The one thing a failure can leave is an empty app folder
/// on Drive: where the create answered, the error names the folder by id, and
/// where the create itself is what failed there is no id to name — a folder
/// create is not idempotent and Drive mints the id, so an answer lost on the
/// way back may have created a folder whose id never arrived. The refusal says
/// so, because a second `init` that does not look first leaves two `coffret-`
/// folders where discovery by enumeration expects one (spec: FM-18).
///
/// One creation or join of a Library runs on a device at a time: a creation
/// started while another, or a [`join_library`], runs is refused with
/// [`Error::AnotherJoinRunning`] once the name is read, before the Passphrase
/// is asked for and before anything of the other is touched (spec: LA-50).
///
/// [`join_library`]: fn@crate::join_library
pub async fn create_library<P, F>(
    request: CreateLibraryRequest,
    enter_passphrase: P,
    open_url: F,
) -> Result<CreatedLibrary>
where
    P: FnOnce() -> Result<Passphrase> + Send,
    F: FnOnce(&str) + Send,
{
    create_library_through(&Reach::this_device(), request, enter_passphrase, open_url).await
}

/// [`create_library`], building its catalog and its Drive calls from `reach`.
///
/// The whole flow, which is what lets a case stand in for the two things it
/// reaches past this crate for and nothing else.
pub(crate) async fn create_library_through<P, F>(
    reach: &Reach,
    request: CreateLibraryRequest,
    enter_passphrase: P,
    open_url: F,
) -> Result<CreatedLibrary>
where
    P: FnOnce() -> Result<Passphrase> + Send,
    F: FnOnce(&str) + Send,
{
    // Everything a refusal can be made of that needs no key, in the order it
    // costs: the name, then the place, and only then a directory. The Library ID
    // is drawn here because the S3 prefix is a function of it, and so is the
    // directory, and nothing about it comes from the Master Key (spec: FM-18).
    let name = library_name(&request.name)?;
    // Before the accounts, where a join may be building one, are looked at,
    // and declared before the staging, so that it is let go of after it
    // however this ends (spec: LA-50).
    let _one_at_a_time = StagingLock::take()?;
    let account = account_of(&request)?;
    let library_id = generate_library_id().map_err(|cause| Error::KeyMaterial { cause })?;
    let dir = LibraryDir::of(library_id)?.called(name.as_str());
    let resolved = resolved_provider(&request.provider, library_id).await?;

    let mut staging = Staging::begin(Flow::Creating, dir.clone())?;
    match build(
        reach,
        &request,
        (library_id, &name),
        resolved,
        account,
        &mut staging,
        enter_passphrase,
        open_url,
    )
    .await
    {
        Ok(built) => publish(staging, &dir, built),
        Err(failure) => {
            staging.discard();
            Err(failure)
        }
    }
}

/// A Library whose every file is written, in the directory it was staged in.
struct Built {
    recovery_code: RecoveryCode,
    settings: DeviceSettings,
    /// The account this Library brings to the device, which takes its name
    /// once the Library has taken its own.
    new_account: Option<NewAccount>,
}

/// Which account a Drive Library is to reference, decided before anything is
/// asked for (spec: SA-8).
///
/// A name that is no account name, a device holding several accounts and no
/// name to say which, and an account consented to through another client than
/// the one named are all refusals that need no key, so a person hears them
/// before choosing a Passphrase.
fn account_of(request: &CreateLibraryRequest) -> Result<Option<(Accounts, Choice)>> {
    let NewProvider::Drive {
        client_id, account, ..
    } = &request.provider
    else {
        return Ok(None);
    };
    let requested = account.as_deref().map(AccountName::parse).transpose()?;
    let accounts = Accounts::open()?;
    let choice = accounts.choose(requested)?;
    if let Choice::Held(held) = &choice {
        Accounts::require_client(
            held,
            MismatchedLibrary::Which(LibraryRef::named(request.name.as_str())),
            client_id,
        )?;
    }
    Ok(Some((accounts, choice)))
}

/// Where the Library turns out to be, for a provider whose answer is known
/// before anything is written.
///
/// S3 is the whole of it: no folder is created there, because a prefix exists
/// by being written under, so the Library's place is resolved by working out
/// its name (spec: FM-18) and the first head is what puts anything there. The
/// one question worth putting to Storage before then is whether the bucket is
/// there at all, and it is put here so that the answer arrives before a
/// Passphrase is chosen and before a file exists to take back.
///
/// Drive's place is not knowable yet — the folder does not exist until a grant
/// has been given and it has been created — so it comes back `None` and is
/// resolved in [`build`].
async fn resolved_provider(
    provider: &NewProvider,
    library_id: LibraryId,
) -> Result<Option<ProviderSettings>> {
    let NewProvider::S3 {
        bucket,
        base_prefix,
        endpoint,
        region,
        path_style,
    } = provider
    else {
        return Ok(None);
    };

    let prefix = library_id
        .app_prefix(base_prefix)
        .map_err(|cause| Error::MalformedStoragePrefix { cause })?;
    let client = s3::client(endpoint.as_deref(), region.as_deref(), *path_style).await;
    s3::check_bucket(&client, bucket).await?;

    Ok(Some(ProviderSettings::S3 {
        bucket: bucket.clone(),
        prefix,
        endpoint: endpoint.clone(),
        region: region.clone(),
        path_style: *path_style,
    }))
}

/// Runs the steps, in the one order they work in.
#[allow(clippy::too_many_arguments)]
async fn build<P, F>(
    reach: &Reach,
    request: &CreateLibraryRequest,
    (library_id, name): (LibraryId, &LibraryName),
    resolved: Option<ProviderSettings>,
    account: Option<(Accounts, Choice)>,
    staging: &mut Staging,
    enter_passphrase: P,
    open_url: F,
) -> Result<Built>
where
    P: FnOnce() -> Result<Passphrase> + Send,
    F: FnOnce(&str) + Send,
{
    // The Master Key first, because the account-cache key envelope the Drive
    // step writes is sealed under a key derived from it (spec: SA-9), and the
    // epoch is the Library's first because this is the Library coming into
    // being.
    let epoch = MasterKeyEpoch::FIRST;
    let key_step = |cause| staging.failed(CreationStep::StoredMasterKey, cause);
    let key_material = |cause| key_step(Error::KeyMaterial { cause });
    let passphrase = enter_passphrase()?;
    let master_key = generate_master_key().map_err(key_material)?;
    let stored = StoredMasterKey::create(&passphrase, &master_key, epoch).map_err(key_material)?;
    StoredMasterKeyFile::write(staging.staged(), &stored).map_err(key_step)?;

    let (provider, store, new_account) = match (resolved, account) {
        (Some(provider), _) => {
            let store = provider_store(&provider).await;
            (provider, store, None)
        }
        (None, Some((accounts, choice))) => {
            drive_folder(
                reach,
                request,
                library_id,
                staging,
                &master_key,
                (&accounts, choice, &passphrase),
                open_url,
            )
            .await?
        }
        (None, None) => unreachable!("a Drive Library resolves its account before a file exists"),
    };

    let settings = DeviceSettings::new(library_id, provider).named(Some(name.as_str().to_owned()));
    library_files::write(staging, &settings, reach)?;
    first_head(
        reach.library_store(store),
        &master_key,
        epoch,
        name,
        staging,
    )
    .await?;

    Ok(Built {
        recovery_code: RecoveryCode::encode(master_key, epoch),
        settings,
        new_account,
    })
}

/// Reaches the account's grant and creates the Library's folder on Drive.
///
/// The grant is the account's rather than the Library's (spec: SA-8): an
/// account the device already holds is reached through a Library referencing
/// it and asks for no consent, and a new one is consented to here. Either way
/// the Library gains the envelope that opens it (spec: SA-9).
async fn drive_folder<F>(
    reach: &Reach,
    request: &CreateLibraryRequest,
    library_id: LibraryId,
    staging: &mut Staging,
    master_key: &MasterKey,
    (accounts, choice, passphrase): (&Accounts, Choice, &Passphrase),
    open_url: F,
) -> Result<(ProviderSettings, Arc<dyn ObjectStore>, Option<NewAccount>)>
where
    F: FnOnce(&str) + Send,
{
    let NewProvider::Drive {
        parent,
        client_id,
        client_secret,
        ..
    } = &request.provider
    else {
        unreachable!("every provider but Drive resolves its place before a file is written");
    };

    let authorization = |cause| staging.failed(CreationStep::Authorization, cause);
    let transport = reach.drive_transport().map_err(authorization)?;
    let bound = account_grant::chosen(
        &transport,
        accounts,
        choice,
        passphrase,
        &request.referencing_passphrase,
        drive::credentials(client_id, client_secret.as_deref()),
        open_url,
    )
    .await
    .map_err(authorization)?;
    AccountEnvelope::write(staging.staged(), master_key, &bound.account, &bound.key)
        .map_err(|cause| staging.failed(CreationStep::AccountEnvelope, cause))?;

    let folder_id = create_app_folder(
        Arc::clone(&transport),
        Arc::clone(&bound.tokens),
        parent,
        library_id,
    )
    .await
    .map_err(|cause| {
        staging.failed(
            CreationStep::AppFolder,
            Error::Drive {
                cause: Box::new(cause),
            },
        )
    })?;
    // From here on a failure leaves a folder behind, and every refusal says so.
    staging.created_folder(folder_id.clone());

    let store: Arc<dyn ObjectStore> = Arc::new(GoogleDrive::new(
        transport,
        bound.tokens,
        DriveSettings::new(&folder_id),
    ));
    Ok((
        ProviderSettings::Drive {
            folder_id,
            client_id: client_id.clone(),
            client_secret: client_secret.clone(),
            account: Some(bound.account.as_str().to_owned()),
        },
        store,
        bound.new_account,
    ))
}

/// The store over a Library's place, for a provider whose place is known
/// before anything is written.
async fn provider_store(provider: &ProviderSettings) -> Arc<dyn ObjectStore> {
    match provider {
        ProviderSettings::S3 {
            bucket,
            prefix,
            endpoint,
            region,
            path_style,
        } => {
            s3::store(
                bucket,
                prefix,
                endpoint.as_deref(),
                region.as_deref(),
                *path_style,
            )
            .await
        }
        ProviderSettings::Drive { .. } => {
            unreachable!("a Drive Library's place is resolved only once its folder is created")
        }
    }
}

/// Writes the Library's first head to its Storage (spec: CP-2, FM-13).
///
/// `head-0` with nothing in it but the Library's name (spec: FM-15), carrying
/// the slot the first commit consumes.
/// Written here, before any other device can know the Library exists, so that
/// no commit ever starts from no head: one that did would reserve a slot of its
/// own, and on a Storage that mints identifiers two of them would both succeed
/// (spec: CP-3).
///
/// The last step, because it is the one that leaves something on Storage that
/// this flow cannot take back. A failure here discards the staging directory
/// like any other, and what reached Storage stays under a Library ID nothing
/// references; a second `init` draws an ID of its own.
async fn first_head(
    store: Arc<dyn ObjectStore>,
    master_key: &MasterKey,
    epoch: MasterKeyEpoch,
    name: &LibraryName,
    staging: &Staging,
) -> Result<()> {
    let keys = ControlKeys::derive(master_key, epoch);
    let written = write_first_head(
        store.as_ref(),
        &keys,
        &CommitPolicy::default(),
        Some(name.clone()),
    )
    .await
    .map_err(|cause| {
        staging.failed(
            CreationStep::FirstHead,
            Error::FirstHead {
                cause: Box::new(cause),
            },
        )
    })?;
    if let Some(record) = written {
        catalog_first_head(staging, record).await;
    }
    Ok(())
}

/// Replays the first head into the new Library's catalog, so that the catalog
/// names the Library from the start (spec: FM-15).
///
/// Recorded rather than raised where it fails: the head is on Storage by now,
/// which this flow cannot take back, and a catalog left standing at nothing is
/// one the Library's first open catches up — name included.
async fn catalog_first_head(staging: &Staging, record: JournalRecord) {
    let applied: std::result::Result<(), IndexError> = async {
        SqliteIndex::open(staging.staged().index_file())?
            .apply(record)
            .await
    }
    .await;
    if let Err(refused) = applied {
        warn!(
            operation = OPERATION,
            reason = %refused.redacted(),
            "the new Library's first head was not replayed into its catalog; its first open \
             catches up"
        );
    }
}

/// Moves the finished directory to the name the Library is known by: its ID.
fn publish(staging: Staging, dir: &LibraryDir, built: Built) -> Result<CreatedLibrary> {
    let path = staging.publish(dir)?;
    // After the Library; see `NewAccount`.
    if let Some(account) = built.new_account {
        account.publish()?;
    }

    // Worth keeping for the life of the Library: this is the moment it came
    // into being. The Library ID names it on Storage and is not key material,
    // and the provider is a constant — nothing here is a path or a secret.
    info!(
        operation = OPERATION,
        library = %built.settings.library_id,
        provider = built.settings.provider.kind(),
        "created a Library"
    );
    Ok(CreatedLibrary {
        recovery_code: built.recovery_code,
        settings: built.settings,
        path,
    })
}
