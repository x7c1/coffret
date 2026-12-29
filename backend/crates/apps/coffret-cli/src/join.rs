//! Taking up a Library another device created.

use clap::{ArgGroup, Args};
use coffret_device::{
    join_library, FoundOnStorage, JoinLibraryRequest, JoinProgress, JoinedLibrary, JoinedProvider,
};

use crate::answer::{Answer, Joined, Ran};
use crate::consent::Asked;
use crate::drive_client;
use crate::refusal::Refusal;
use crate::report::Report;
use crate::storage_location::{account, storage};
use coffret_shell::{passphrase, recovery_code};

/// Exactly one provider, and only the flags that provider has.
///
/// The same shape `init` takes, with one difference that is the whole of what
/// joining means: the flags name the Library's *own* folder rather than
/// somewhere to make one. `--folder-id` is the app folder itself, and
/// `--prefix` is the whole prefix ending in `coffret-<library id>/` — which is
/// what `init` printed and what the provider's own interface shows. On Drive the
/// folder may be left out, and the Library is the one the Recovery Code opens.
/// And no name: the Library's name is its own, and the join reads it from the
/// Library once the Recovery Code has opened it.
#[derive(Args)]
#[command(group(ArgGroup::new("provider").required(true).args(["drive", "s3"])))]
pub struct JoinArgs {
    /// The Library is in Google Drive
    #[arg(long, requires = "client_id")]
    drive: bool,
    /// The Library's own folder on Drive, by the id Drive minted for it — the
    /// one in that folder's address in Drive, and the one `init` printed.
    /// Optional: left out, the join looks through the Libraries in the account
    /// and takes the one the Recovery Code opens. Give it where that does not
    /// find the Library
    #[arg(long, conflicts_with = "s3")]
    folder_id: Option<String>,
    /// The OAuth desktop client to authorize as, by the id of a desktop client
    /// registered in the account owner's own Cloud project; required, because
    /// coffret has no built-in one and this id decides which application this
    /// device reaches the Library as. The client secret, where that client was
    /// registered with one, is read from COFFRET_DRIVE_CLIENT_SECRET rather
    /// than typed: it is configuration this Library stores and re-reads on
    /// every token refresh, and a flag would leave it in the shell history and
    /// the process table
    ///
    /// One way to put that secret in the environment without the shell
    /// history keeping a copy of it:
    ///
    ///   read -rs COFFRET_DRIVE_CLIENT_SECRET && export COFFRET_DRIVE_CLIENT_SECRET
    ///   coffret join --drive --client-id CLIENT_ID
    ///   unset COFFRET_DRIVE_CLIENT_SECRET
    #[arg(long, conflicts_with = "s3", verbatim_doc_comment)]
    client_id: Option<String>,
    /// The name this device gives the Storage account the Library's grant is
    /// kept under: 1 to 64 ASCII letters, digits, '-' or '_'. Left out, each
    /// account this device holds is tried and the one whose Drive has the
    /// Library is taken, with a consent asked for only when none does — and then
    /// only on a device holding no account yet. Given, the Library uses that
    /// account, or a new one consented to here. A name cannot be changed yet
    #[arg(long, conflicts_with = "s3")]
    account: Option<String>,

    /// The Library is in an S3 bucket; the credentials are whichever the AWS
    /// SDK resolves — the environment, then a profile — and none is asked for
    /// here
    #[arg(long, requires = "bucket", requires = "prefix")]
    s3: bool,
    /// The bucket the Library is in
    #[arg(long, conflicts_with = "drive")]
    bucket: Option<String>,
    /// The Library's own prefix: the base prefix it was created under with
    /// `coffret-<library id>/` after it, ending in `/`. Not the base prefix
    /// itself — that is what `init --prefix` takes, and it holds every Library
    /// kept at that location rather than this one
    #[arg(long, conflicts_with = "drive")]
    prefix: Option<String>,
    /// The S3 endpoint to talk to, where it is not AWS's own
    #[arg(long, conflicts_with = "drive")]
    endpoint: Option<String>,
    /// The region to sign for, where the AWS SDK's own resolution is not to
    /// decide it
    #[arg(long, conflicts_with = "drive")]
    region: Option<String>,
    /// Address the bucket as a path segment rather than as a subdomain
    #[arg(long, conflicts_with = "drive")]
    path_style: bool,

    // Last, and next to each other: `--help` then lists the two secrets in the
    // order standard input has to carry them.
    /// Read the Recovery Code from one line of standard input instead of asking
    /// for it without echo. With --passphrase-stdin, give the Recovery Code on
    /// the first line and this device's Passphrase on the next
    #[arg(long)]
    recovery_code_stdin: bool,
    /// Read the Passphrase from one line of standard input instead of asking
    /// for it twice, which is what a script does
    #[arg(long)]
    passphrase_stdin: bool,
}

pub async fn run(args: JoinArgs) -> anyhow::Result<Ran> {
    let provider = provider(&args)?;
    let asked = Asked::default();

    // Chosen twice rather than entered once: the Passphrase is this device's
    // own, not the one the Library was created under (spec: DK-6), and there is
    // nothing here to check a typo against — the stored form this makes is this
    // device's alone (spec: KD-9).
    let joined = join_library(
        JoinLibraryRequest {
            provider,
            referencing_passphrase: passphrase::referencing(args.passphrase_stdin),
            progress: JoinProgress::unwatched(),
        },
        recovery_code::entering(args.recovery_code_stdin),
        passphrase::choosing(args.passphrase_stdin),
        |url| crate::consent::ask("join", url, &asked),
    )
    .await
    .map_err(drive_client::explaining)?;

    // Everything it says is on standard error, so it is said in either form.
    report(&joined);
    Ok(Ran::found(
        Report::of(&joined.findings),
        Answer::Joined(Joined::new(&joined, asked.get())),
        &joined.findings,
    ))
}

/// What the flags say about where the Library already is.
fn provider(args: &JoinArgs) -> anyhow::Result<JoinedProvider> {
    if args.drive {
        // `--drive` requires the client ID, so clap has already refused a line
        // without one.
        let Some(client_id) = args.client_id.clone() else {
            return Err(Refusal::FlagsMissing {
                provider: "--drive",
                needs: "--client-id",
            }
            .into());
        };
        let client_secret = drive_client::client_secret()?;
        return Ok(JoinedProvider::Drive {
            folder_id: args.folder_id.clone(),
            client_id,
            client_secret,
            account: args.account.clone(),
        });
    }

    let (Some(bucket), Some(prefix)) = (args.bucket.clone(), args.prefix.clone()) else {
        return Err(Refusal::FlagsMissing {
            provider: "--s3",
            needs: "--bucket and --prefix",
        }
        .into());
    };
    Ok(JoinedProvider::S3 {
        bucket,
        prefix,
        endpoint: args.endpoint.clone(),
        region: args.region.clone(),
        path_style: args.path_style,
    })
}

/// Says what this device now holds, and what it does not.
///
/// The Library's name first, as the join read it from the Library, since it is
/// what every later command names the Library by. No Recovery Code: the one
/// that went in is the one that exists, and printing it back would put a second
/// copy of the Master Key on a terminal that did not ask for one. Nothing of
/// the Library is on this device's disk until the first fetch, which is worth
/// saying so that nobody reads an empty folder as a Library that turned out to
/// be empty.
fn report(joined: &JoinedLibrary) {
    match &joined.settings.name {
        Some(name) => eprintln!("\nJoined the Library {name:?}."),
        // Nothing on this device carries a name for it yet, so `--library`
        // finds nothing until an open has read one: the ID is what names it.
        None => eprintln!(
            "\nJoined the Library. Its name is read from it the first time it is opened; \
             until then, name it with --library-id {}.",
            joined.settings.library_id
        ),
    }
    eprintln!("The Library is at {}.", joined.path.display());
    eprintln!("Library ID: {}", joined.settings.library_id);
    eprintln!("On Storage: {}", storage(&joined.settings.provider));
    if let Some(account) = account(&joined.settings.provider) {
        eprintln!("Account on this device: {account}");
    }
    if let Some(said) = nothing_there_yet(joined.found) {
        eprintln!("\n{said}");
    }
    // Neither a name read under the code nor a Keyring it opened says that the
    // code is this Library's.
    if joined.found == FoundOnStorage::TheLibrary
        && joined.settings.name.is_none()
        && !joined.code_opened
    {
        eprintln!(
            "\nThe Recovery Code could not be checked against the Library, whose Keyring could \
             not be read. If the Library still has no name once Storage answers, the code may be \
             another Library's: delete the Library's directory above, and join again."
        );
    }
    // A committed Keyring set the join's catch-up found short (spec: KL-15).
    for finding in &joined.findings {
        eprintln!("\n{finding}");
    }
    eprintln!(
        "\nNothing of the Library is on this device yet. Map a folder, then run \
         `coffret fetch`."
    );
}

/// What a person is told when the place they joined holds nothing of a Library.
///
/// Both of the things this can mean are worth hearing, and the sentence has to
/// serve both because nothing here can tell them apart: a prefix with a
/// character wrong in its Library ID holds nothing, and so does a Library an
/// earlier version created and nobody has synced — a Library created now holds
/// its first head from the start. The first person finds out now rather than
/// after a `fetch` that reports nothing and exits successfully; the second is
/// told why their Library looks empty.
///
/// It is not a refusal. The join has happened either way, and refusing the
/// second person's perfectly good Library to catch the first's typo would be
/// the worse trade.
fn nothing_there_yet(found: FoundOnStorage) -> Option<&'static str> {
    match found {
        FoundOnStorage::TheLibrary => None,
        FoundOnStorage::NothingYet => Some(
            "Storage holds nothing of this Library yet. That is what somewhere that is not \
             this Library's looks like, so check the place above. A Library an earlier \
             version created and nobody has synced looks like this too.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A Library whose place holds something says nothing extra: the ordinary
    // join is the one that works, and a line about it would be noise.
    #[test]
    fn a_library_that_is_there_is_not_remarked_on() {
        assert_eq!(nothing_there_yet(FoundOnStorage::TheLibrary), None);
    }

    // The one sentence both of the empty cases get, because from here they are
    // the same answer: a prefix that is not this Library's at all, and a Library
    // an earlier version created and never synced.
    #[test]
    fn a_place_holding_nothing_is_said_to_hold_nothing_and_why_that_is_two_things() {
        let said = nothing_there_yet(FoundOnStorage::NothingYet)
            .expect("an empty place is worth a sentence");
        assert!(
            said.contains("nothing of this Library yet"),
            "it must say what was found: {said}",
        );
        assert!(
            said.contains("nobody has synced") && said.contains("not this Library's"),
            "and that it is two different things: {said}",
        );
    }
}
