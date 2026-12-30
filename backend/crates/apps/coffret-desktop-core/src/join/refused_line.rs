use coffret_device::{Error, JoinRefusal};

/// What a refused join tells the person: one sentence they can act on, naming
/// no path, no folder and nothing they entered (spec: LA-50).
pub(super) fn refused_line(refused: &Error) -> &'static str {
    match refused.join_refusal() {
        JoinRefusal::MalformedRecoveryCode => {
            "That is not a Recovery Code. Compare it with the one you kept, and enter it again."
        }
        JoinRefusal::ConsentRefused => {
            "The access was not granted in the browser, so nothing was joined. \
             Try again, and allow access on the page that opens."
        }
        JoinRefusal::ConsentTimedOut => {
            "Nobody granted the access in the browser in time, so nothing was joined. \
             Try again, and allow access on the page that opens."
        }
        JoinRefusal::WrongGrant => {
            "What was granted in the browser is not the access Coffret needs. \
             Try again, and allow what the page asks for."
        }
        // The first is of a client given without its secret, which this window
        // takes no submission without.
        JoinRefusal::ClientSecretNeeded | JoinRefusal::ClientRefused => {
            "Google refused the OAuth client. Check its ID and its secret."
        }
        JoinRefusal::Unreachable => {
            "Google Drive could not be reached. Check the network and try again."
        }
        JoinRefusal::NoLibraryOpens => {
            "No Library in this Google account opens with this Recovery Code. The code may be \
             another Library's, or one from before the Library's keys were changed, or the \
             Library may be in another account. Check the code, and the account you choose in \
             the browser."
        }
        JoinRefusal::NoLibraryInAccount => {
            "This OAuth client sees no Library in this Google account. The client has to be \
             of the Google Cloud project the Library was created through. Check the client ID, \
             and the account you choose in the browser."
        }
        JoinRefusal::LibraryUnread => {
            "A Library in this Google account could not be read from Google Drive, so it is not \
             known whether it is the one this Recovery Code opens. Check the network and try again."
        }
        JoinRefusal::KeyringDamaged => {
            "No Library in this Google account opens with this Recovery Code, but the keys of \
             one there are damaged or missing, so that one may be yours. The coffret command can \
             still join it, given its folder: coffret join --drive --folder-id."
        }
        JoinRefusal::LibraryHere => {
            "That Library is already on this device. Open it with its Passphrase."
        }
        JoinRefusal::AnotherJoin => {
            "Coffret is already joining a Library, or creating one, on this device, in another \
             window or from the command line. Wait for that to finish, or cancel it there, and \
             try again."
        }
        // The first three are of a folder that was given, and this window asks for
        // none.
        JoinRefusal::FolderNotFound
        | JoinRefusal::NotALibraryFolder
        | JoinRefusal::NotThisRecoveryCode
        | JoinRefusal::Other => {
            "The Library could not be joined. Try again; if it fails again, Coffret's log says why."
        }
    }
}
