use coffret_device::Passphrase;
use zeroize::Zeroizing;

/// What a join needs of the person, as the door has read and checked it.
///
/// It carries the Recovery Code and the Passphrase chosen, each in a type that
/// wipes it, so it has no `Debug` and is not `Clone`.
pub(crate) struct JoinRequest {
    /// The Library's app folder, by the ID Drive minted for it, where the
    /// person gave one: without it, the Library is the one the Recovery Code
    /// opens (spec: FM-18).
    pub(crate) folder_id: Option<String>,
    pub(crate) client_id: String,
    pub(crate) client_secret: Option<String>,
    pub(crate) recovery_code: Zeroizing<String>,
    /// The Passphrase the join stores the Master Key under, as typed first.
    pub(crate) passphrase: Passphrase,
    /// The same Passphrase as typed the second time, which opens the Library
    /// once the join has ended: the join spends the first, and neither is
    /// copied (spec: DK-7).
    pub(crate) opening: Passphrase,
}
