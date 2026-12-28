use std::sync::Arc;

use coffret_device::{LibraryDir, Redacted};
use zeroize::Zeroizing;

use super::{run, JoinRefused, JoinRequest, JoinTurn};
use crate::shared::Shared;

/// Begins the join `request` asks for, for the window whose token is `token`,
/// and comes back at once: it goes on on the core's runtime, and where it
/// stands is `shared.joins`'s to say.
///
/// Refused where a Library is on this device already, and where another join is
/// under way. The caller holds `shared.opening`, so that of two submissions at
/// once the second sees what the first did.
pub(crate) fn begin(
    shared: &Arc<Shared>,
    token: Zeroizing<String>,
    request: JoinRequest,
) -> Result<(), JoinRefused> {
    // Asked first, because a join that has put its Library here and has not
    // ended yet is both, and under way is the one that explains it.
    if shared.joins.under_way() {
        return Err(JoinRefused::UnderWay);
    }
    // Any whole Library directory, one whose settings cannot be read as well:
    // a device that holds one is not a device that holds none.
    match LibraryDir::on_this_device() {
        Ok(held) if held.is_empty() => {}
        Ok(_) => return Err(JoinRefused::LibraryHere),
        Err(refused) => {
            tracing::warn!(
                error = %refused.redacted(),
                "whether a Library is on this device could not be read for a join",
            );
            return Err(JoinRefused::LibrariesUnread);
        }
    }
    let turn = JoinTurn::take(shared).ok_or(JoinRefused::UnderWay)?;
    tokio::spawn(run(turn, token, request));
    Ok(())
}
