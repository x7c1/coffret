use std::sync::Arc;

use coffret_model::LibraryId;
use coffret_usecase::ObjectStore;

use super::FoundOnStorage;
use crate::accounts::NewAccount;
use crate::device_settings::ProviderSettings;

/// Where the Library a join takes up turned out to be, and what that place
/// holds.
pub(super) struct Located {
    /// The Library, as the name of its folder or its prefix says (spec: FM-18).
    pub(super) library_id: LibraryId,
    /// The place, as the settings record it.
    pub(super) provider: ProviderSettings,
    /// Whether anything of the Library is there.
    pub(super) found: FoundOnStorage,
    /// Whether the Recovery Code opened the Library's Keyring there.
    pub(super) code_opened: bool,
    /// The account consented to for this join, where there was one.
    pub(super) new_account: Option<NewAccount>,
    /// The Storage of that place.
    pub(super) store: Arc<dyn ObjectStore>,
}
