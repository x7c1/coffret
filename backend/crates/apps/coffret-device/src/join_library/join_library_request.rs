/// Everything a device joining an existing Library is told.
///
/// No name: the Library's name is its own, kept in its catalog, and the join
/// reads it from there (spec: FM-15). The Recovery Code and Passphrase both
/// reach [`join_library`](super::join_library) through callbacks, so every
/// refusal needing no key is made before a person is asked for either secret.
#[derive(Debug)]
pub struct JoinLibraryRequest {
    /// Where the Library already lives.
    pub provider: JoinedProvider,
    /// Who is asked for the Passphrase of a Library already referencing an
    /// account, where the new Library's own opens none of them (spec: SA-9).
    pub referencing_passphrase: crate::ReferencingPassphrase,
    /// Who is told how far the join has got in reading the Library's catalog.
    pub progress: super::JoinProgress,
}

/// Where a Library this device is joining already is.
///
/// A place that is named is the app folder itself rather than what it is under,
/// which is the difference from creating one: the folder exists, another device
/// made it, and the Library ID is read back out of its name (spec: FM-18). On
/// Google Drive it need not be named at all, since the Recovery Code says which
/// folder it is; on S3 it does, and a person gives what `init` printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinedProvider {
    /// The Library's folder on Google Drive.
    Drive {
        /// The app folder itself, by the id Drive minted for it, or `None` to
        /// have it found: of the Libraries' folders the account shows, the one
        /// whose Keyring opens under the Recovery Code (spec: FM-18, RV-3).
        ///
        /// Drive names files by id and not by name, so an id is the whole of
        /// what says which folder; its *name* is what says which Library, and
        /// the join reads that back before it records anything.
        folder_id: Option<String>,
        /// The OAuth client to authorize as. It has to be a desktop client:
        /// the flow redirects to a loopback port the operating system picks,
        /// which a web client cannot be registered for.
        client_id: String,
        /// The client secret, for a client registered with one.
        client_secret: Option<String>,
        /// The device-local name of the account the Library's grant is kept
        /// under (spec: SA-8).
        ///
        /// Left out, the join tries each account the device holds and takes
        /// the one whose Drive has the Library, asking for a consent only when
        /// none does — and then only on a device that holds no account yet,
        /// since the new one needs a name once there is another. Given, the
        /// Library references that account: the one the device holds, or a new
        /// one consented to here.
        account: Option<String>,
    },
    /// The Library's prefix of an S3 bucket.
    S3 {
        /// The bucket the Library is in.
        bucket: String,
        /// The Library's own prefix, ending in `coffret-<library id>/`.
        ///
        /// The whole prefix and not the base under it: which Library this is has
        /// to be decided by what was typed rather than guessed at, and a base
        /// alone would name every Library kept at that location (spec: FM-18).
        prefix: String,
        /// The S3 endpoint to talk to, where it is not AWS's own.
        endpoint: Option<String>,
        /// The region to sign for, where the SDK's own resolution is not to
        /// decide it.
        region: Option<String>,
        /// Whether the bucket is addressed as a path segment rather than as a
        /// subdomain.
        path_style: bool,
    },
}
