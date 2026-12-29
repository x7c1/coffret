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
        JoinRefusal::ClientSecretNeeded => {
            "Google refused the OAuth client: it has a client secret, which has to be entered too."
        }
        JoinRefusal::ClientRefused => {
            "Google refused the OAuth client. Check its ID and its secret."
        }
        JoinRefusal::Unreachable => {
            "Google Drive could not be reached. Check the network and try again."
        }
        JoinRefusal::FolderNotFound => {
            "Google Drive shows no such folder to Coffret. Check the folder, the Google account \
             chosen in the browser, and that the OAuth client is the one the Library was made with."
        }
        JoinRefusal::NotALibraryFolder => {
            "That folder is not a Library's own folder. \
             Open the one whose name starts with \u{201c}coffret-\u{201d} and copy its address, or \
             leave the field empty."
        }
        JoinRefusal::NotThisRecoveryCode => {
            "The Library in that folder does not open with this Recovery Code. The code is \
             another Library's, or one from before that Library's keys were changed. Check the \
             code, or leave the folder empty to have Coffret look for the Library the code opens."
        }
        JoinRefusal::NoLibraryOpens => {
            "No Library in this Google account opens with this Recovery Code. The code may be \
             another Library's, or one from before the Library's keys were changed, or the \
             Library may be in another account. Check the code, and the account you choose in \
             the browser. If both are right, fill in the Library's folder."
        }
        JoinRefusal::NoLibraryInAccount => {
            "This OAuth client sees no Library in this Google account. The client has to be \
             of the Google Cloud project the Library was created through. Check the client ID, \
             and the account you choose in the browser. If both are right, fill in the Library's folder."
        }
        JoinRefusal::LibraryUnread => {
            "A Library in this Google account could not be read from Google Drive, so it is not \
             known whether it is the one this Recovery Code opens. Check the network and try again."
        }
        JoinRefusal::KeyringDamaged => {
            "No Library in this Google account opens with this Recovery Code, but the keys of \
             one there are damaged or missing, so that one may be yours. To join it all the same, \
             fill in the Library's folder."
        }
        JoinRefusal::LibraryHere => {
            "That Library is already on this device. Open it with its Passphrase."
        }
        JoinRefusal::AnotherJoin => {
            "Coffret is already joining a Library on this device, in another window or from the \
             command line. Wait for that to finish, or cancel it there, and try again."
        }
        JoinRefusal::Other => {
            "The Library could not be joined. Try again; if it fails again, Coffret's log says why."
        }
    }
}
