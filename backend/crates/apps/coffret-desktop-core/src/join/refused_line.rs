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
             Open the one whose name starts with \u{201c}coffret-\u{201d}, and copy its address."
        }
        JoinRefusal::LibraryHere => {
            "That Library is already on this device. Open it with its Passphrase."
        }
        JoinRefusal::Other => {
            "The Library could not be joined. Try again; if it fails again, Coffret's log says why."
        }
    }
}
