use coffret_usecase::LibraryKeys;

use super::library_of_place::library_of_prefix;
use super::library_search::refuse_another_library;
use super::located::Located;
use super::{FoundOnStorage, JoinedProvider};
use crate::device_settings::ProviderSettings;
use crate::error::{CreationStep, Result};
use crate::reach::Reach;
use crate::s3;
use crate::staging::Staging;

/// Where the Library turns out to be, for a provider whose answer is knowable
/// before a grant exists, and what that place turned out to hold.
///
/// S3, and only S3: the prefix that was typed says which Library it is, and two
/// questions go to Storage — whether the bucket is there at all, and whether the
/// prefix holds any head or Index Snapshot of the Library. Drive is
/// asked the second of those too, but only in [`drive_library`]: every call to
/// Drive needs a grant, and asking for one is a browser and a person.
///
/// Both questions are asked here, before either secret is read, because neither
/// needs one: nobody should type a Passphrase to be told their bucket does not
/// answer.
///
/// [`drive_library`]: super::drive_library::drive_library
pub(super) async fn resolved_provider(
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

/// The Library at the S3 place [`resolved_provider`] found, once its Keyring has
/// not turned out to be another Recovery Code's.
pub(super) async fn s3_library(
    reach: &Reach,
    provider: ProviderSettings,
    found: FoundOnStorage,
    keys: &LibraryKeys,
    staging: &Staging,
) -> Result<Located> {
    let ProviderSettings::S3 {
        bucket,
        prefix,
        endpoint,
        region,
        path_style,
    } = &provider
    else {
        unreachable!("only an S3 Library's place is resolved without a grant");
    };
    let library_id = library_of_prefix(prefix)?;
    let store = s3::store(
        bucket,
        prefix,
        endpoint.as_deref(),
        region.as_deref(),
        *path_style,
    )
    .await;
    let store = reach.library_store(store);
    let code_opened = refuse_another_library(store.as_ref(), keys)
        .await
        .map_err(|cause| staging.failed(CreationStep::KeyringTrial, cause))?;
    Ok(Located {
        library_id,
        provider,
        found,
        code_opened,
        new_account: None,
        store,
    })
}
