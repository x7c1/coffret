//! How a Library reaches the grant of the account it references: set up for a
//! Library being put on this device, and opened for one already here
//! (spec: SA-8, SA-9).

use std::collections::VecDeque;
use std::sync::Arc;

use coffret_format::generate_account_cache_key;
use coffret_model::{AccountCacheKey, MasterKey, Passphrase};
use google_drive_store::{AccessTokens, ClientCredentials, HttpTransport};

use crate::account_dir::AccountDir;
use crate::account_envelope::AccountEnvelope;
use crate::account_name::AccountName;
use crate::account_settings::AccountSettings;
use crate::accounts::{Accounts, Choice, NewAccount};
use crate::device_settings::{DeviceSettings, ProviderSettings};
use crate::drive;
use crate::error::{Error, MismatchedLibrary, Result};
use crate::library_dir::LibraryDir;
use crate::referencing_passphrase::ReferencingPassphrase;

/// The grant of the account a Library being put on this device references.
pub(crate) struct Bound {
    /// The account the Library is to reference.
    pub(crate) account: AccountName,
    /// That account's account-cache key, for the Library's envelope.
    pub(crate) key: Arc<AccountCacheKey>,
    /// What a call to Drive is made with, minted from the account's cache.
    pub(crate) tokens: Arc<dyn AccessTokens>,
    /// The account, where this Library is the one bringing it to the device;
    /// published once the Library is in place (see [`NewAccount`]).
    pub(crate) new_account: Option<NewAccount>,
}

/// Sets up the grant of a Library being put on this device, on the account
/// `choice` names.
///
/// An account the device holds is reached through a Library already
/// referencing it — the one place its key is kept (spec: SA-9) — unlocked with
/// `passphrase`, or failing that with the Passphrase `referencing` is asked for,
/// and costs no consent while its cache holds a grant. A new one draws its own
/// account-cache key and is consented to (spec: KD-12, SA-4).
pub(crate) async fn chosen<F>(
    transport: &Arc<dyn HttpTransport>,
    accounts: &Accounts,
    choice: Choice,
    passphrase: &Passphrase,
    referencing: &ReferencingPassphrase,
    credentials: ClientCredentials,
    open_url: F,
) -> Result<Bound>
where
    F: FnOnce(&str) + Send,
{
    match choice {
        Choice::Held(dir) => {
            let key = Arc::new(accounts.key_for(dir.name(), passphrase, referencing)?);
            let cache = drive::token_cache(&dir, Arc::clone(&key));
            if cache.load()?.is_none() {
                // The account is here and its grant is not: it is renewed here
                // rather than left for the next run to find missing.
                drive::consent(transport, credentials.clone(), cache.clone(), open_url).await?;
            }
            Ok(Bound {
                account: dir.name().clone(),
                key,
                tokens: drive::tokens(transport, credentials, cache),
                new_account: None,
            })
        }
        Choice::New(name) => {
            let key = Arc::new(
                generate_account_cache_key().map_err(|cause| Error::KeyMaterial { cause })?,
            );
            let settings =
                AccountSettings::new(credentials.client_id(), credentials.client_secret());
            let new_account = NewAccount::begin(&name, &settings)?;
            let cache = drive::token_cache(new_account.staged(), Arc::clone(&key));
            drive::consent(transport, credentials.clone(), cache.clone(), open_url).await?;
            Ok(Bound {
                account: name,
                key,
                tokens: drive::tokens(transport, credentials, cache),
                new_account: Some(new_account),
            })
        }
    }
}

/// The grants of the accounts this device holds, one after another, for a join
/// to look for its Library through (spec: SA-8).
///
/// Every account consented to through `credentials`' client is among them — one
/// consented to another client holds a grant renewed only through that client,
/// so it cannot serve a Library naming this one — and one whose cache holds no
/// grant is passed over. A join asks for a consent only when the Library is
/// reached through none of them.
///
/// The order is the point, and so is that each is opened only as it is asked
/// for. Asking an account's Drive takes opening its cache, and opening its cache
/// takes the Passphrase of a Library that references it. The accounts the new
/// Library's own Passphrase opens cost nobody anything, so every one of them
/// comes first; only where none of them has the Library is a person asked for
/// another Library's Passphrase — one account at a time, stopping at the first
/// that has it — so a device kept under one Passphrase asks nothing and one that
/// is not asks as little as it can.
pub(crate) struct HeldGrants<'a> {
    transport: &'a Arc<dyn HttpTransport>,
    accounts: &'a Accounts,
    passphrase: &'a Passphrase,
    referencing: &'a ReferencingPassphrase,
    credentials: &'a ClientCredentials,
    /// The accounts the new Library's Passphrase has not been tried on.
    untried: VecDeque<&'a AccountDir>,
    /// The ones it did not open.
    unopened: VecDeque<&'a AccountDir>,
}

impl<'a> HeldGrants<'a> {
    pub(crate) fn of(
        transport: &'a Arc<dyn HttpTransport>,
        accounts: &'a Accounts,
        passphrase: &'a Passphrase,
        referencing: &'a ReferencingPassphrase,
        credentials: &'a ClientCredentials,
    ) -> Self {
        Self {
            transport,
            accounts,
            passphrase,
            referencing,
            credentials,
            untried: accounts.held().collect(),
            unopened: VecDeque::new(),
        }
    }

    /// The next account's grant, or `None` once every one has been handed over.
    ///
    /// An account that cannot be opened at all, with nobody to ask or with a
    /// Passphrase that does not open the Library named, is an error that ends
    /// the join: consenting past it could keep a second cache for an account the
    /// device already holds.
    pub(crate) fn next(&mut self) -> Result<Option<Bound>> {
        while let Some(dir) = self.untried.pop_front() {
            let same_client = AccountSettings::read(dir)?
                .is_some_and(|settings| settings.client_id == self.credentials.client_id());
            if !same_client {
                continue;
            }
            match self.accounts.key_through(dir.name(), self.passphrase) {
                Some(key) => {
                    if let Some(bound) = self.grant_of(dir, key) {
                        return Ok(Some(bound));
                    }
                }
                None => self.unopened.push_back(dir),
            }
        }
        while let Some(dir) = self.unopened.pop_front() {
            let key = self
                .accounts
                .key_for(dir.name(), self.passphrase, self.referencing)?;
            if let Some(bound) = self.grant_of(dir, key) {
                return Ok(Some(bound));
            }
        }
        Ok(None)
    }

    /// The grant of `account`, where its cache holds one.
    fn grant_of(&self, account: &AccountDir, key: AccountCacheKey) -> Option<Bound> {
        let key = Arc::new(key);
        let cache = drive::token_cache(account, Arc::clone(&key));
        matches!(cache.load(), Ok(Some(_))).then(|| Bound {
            account: account.name().clone(),
            key,
            tokens: drive::tokens(self.transport, self.credentials.clone(), cache),
            new_account: None,
        })
    }
}

/// The account a Library already on this device references, opened.
pub(crate) struct Opened {
    /// Where the account's grant is kept.
    pub(crate) account: AccountDir,
    /// The account-cache key the Library's envelope yielded.
    pub(crate) key: Arc<AccountCacheKey>,
}

/// What a Library on this device turned out to reference.
pub(crate) enum LibraryGrant {
    /// An account, opened through the Library's envelope.
    Opened(Opened),
    /// No account.
    Unbound,
}

/// Opens the account a Drive Library references (spec: SA-9).
///
/// `requested` is an account the person named for this Library. A Library that
/// already references another is refused rather than moved: the name is bound
/// into its envelope.
pub(crate) fn of_library(
    dir: &LibraryDir,
    settings: &DeviceSettings,
    master_key: &MasterKey,
    requested: Option<&AccountName>,
) -> Result<LibraryGrant> {
    let Some(account) = named_account(settings)? else {
        return Ok(LibraryGrant::Unbound);
    };
    if let Some(requested) = requested.filter(|requested| **requested != account) {
        return Err(Error::AccountFixed {
            library: dir.which(),
            account: account.as_str().to_owned(),
            requested: requested.as_str().to_owned(),
        });
    }

    let key = Arc::new(AccountEnvelope::open(dir, master_key, &account)?);
    let account_dir = AccountDir::resolve(&account)?;
    Accounts::require_client(
        &account_dir,
        MismatchedLibrary::Which(dir.which()),
        drive_client(settings).0,
    )?;
    Ok(LibraryGrant::Opened(Opened {
        account: account_dir,
        key,
    }))
}

/// Brings a Library that references no account onto one, for a renewal that is
/// about to consent for it.
///
/// The choice `init` makes, and the envelope and the settings written before
/// the grant is: the account then has a Library naming it from the moment it
/// exists.
pub(crate) fn bind(
    dir: &LibraryDir,
    settings: &mut DeviceSettings,
    master_key: &MasterKey,
    passphrase: &Passphrase,
    accounts: &Accounts,
    requested: Option<AccountName>,
) -> Result<Opened> {
    let (client_id, _) = drive_client(settings);
    let (account, key) = match accounts.choose(requested)? {
        Choice::Held(held) => {
            Accounts::require_client(&held, MismatchedLibrary::Which(dir.which()), client_id)?;
            let key =
                accounts.key_for(held.name(), passphrase, &ReferencingPassphrase::unasked())?;
            (held, key)
        }
        Choice::New(name) => {
            let key = generate_account_cache_key().map_err(|cause| Error::KeyMaterial { cause })?;
            (AccountDir::resolve(&name)?, key)
        }
    };
    AccountEnvelope::write(dir, master_key, account.name(), &key)?;
    record_account(dir, settings, account.name())?;
    Ok(Opened {
        account,
        key: Arc::new(key),
    })
}

/// The account a Library's settings name, if any.
fn named_account(settings: &DeviceSettings) -> Result<Option<AccountName>> {
    match &settings.provider {
        ProviderSettings::Drive {
            account: Some(account),
            ..
        } => AccountName::parse(account).map(Some),
        _ => Ok(None),
    }
}

/// The client a Drive Library's settings name, and its secret.
fn drive_client(settings: &DeviceSettings) -> (&str, Option<&str>) {
    match &settings.provider {
        ProviderSettings::Drive {
            client_id,
            client_secret,
            ..
        } => (client_id, client_secret.as_deref()),
        ProviderSettings::S3 { .. } => unreachable!("only a Drive Library references an account"),
    }
}

/// Records in the Library's settings that it references `account`.
fn record_account(
    dir: &LibraryDir,
    settings: &mut DeviceSettings,
    account: &AccountName,
) -> Result<()> {
    if let ProviderSettings::Drive {
        account: recorded, ..
    } = &mut settings.provider
    {
        *recorded = Some(account.as_str().to_owned());
    }
    settings.write(dir)
}
