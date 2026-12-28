use crate::RecoveryCodeDefect;

/// Why a join submitted through the door was not begun.
///
/// The submission itself is answered with one of these, before anything is asked
/// of Google. A join that fails after it has begun is told through
/// [`JoinStage::Refused`](super::JoinStage::Refused) instead.
#[derive(Debug)]
pub(crate) enum JoinRefused {
    /// A folder was given, and is neither an address Drive shows a folder at nor
    /// an ID.
    NotAFolder,
    /// No OAuth client was named.
    NoClient,
    /// The Recovery Code is empty, or longer than one is.
    RecoveryCode(RecoveryCodeDefect),
    /// No Passphrase was chosen.
    EmptyPassphrase,
    /// The Passphrase was typed two ways.
    PassphrasesDiffer,
    /// A Library is on this device already.
    LibraryHere,
    /// Another join is under way.
    UnderWay,
    /// Whether a Library is on this device could not be read, which the log says
    /// more of.
    LibrariesUnread,
}

impl JoinRefused {
    /// The one sentence the window shows, which repeats nothing entered.
    pub(crate) fn line(&self) -> &'static str {
        match self {
            Self::NotAFolder => {
                "That is not the address of a folder in Google Drive. \
                 Open the Library's folder in your browser and copy the whole address, or leave \
                 the field empty."
            }
            Self::NoClient => "Enter the OAuth client ID.",
            Self::RecoveryCode(RecoveryCodeDefect::Empty) => "Enter the Recovery Code.",
            Self::RecoveryCode(RecoveryCodeDefect::TooLong) => {
                "That is too long to be a Recovery Code. Enter the code and nothing else."
            }
            Self::EmptyPassphrase => "Choose a Passphrase for this device.",
            Self::PassphrasesDiffer => "The two Passphrases are not the same.",
            Self::LibraryHere => {
                "A Library is already on this device. Open it with its Passphrase."
            }
            Self::UnderWay => "A Library is already being joined.",
            Self::LibrariesUnread => "The Libraries on this device could not be listed. Try again.",
        }
    }

    /// The fixed word the log records it by (spec: EL-1).
    pub(crate) fn word(&self) -> &'static str {
        match self {
            Self::NotAFolder => "folder",
            Self::NoClient => "client",
            Self::RecoveryCode(RecoveryCodeDefect::Empty) => "recovery_code_empty",
            Self::RecoveryCode(RecoveryCodeDefect::TooLong) => "recovery_code_too_long",
            Self::EmptyPassphrase => "passphrase_empty",
            Self::PassphrasesDiffer => "passphrases_differ",
            Self::LibraryHere => "library_here",
            Self::UnderWay => "under_way",
            Self::LibrariesUnread => "libraries_unread",
        }
    }
}
