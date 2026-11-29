use std::collections::BTreeSet;

use coffret_model::EntryPath;

use super::KeptPieceList;

/// What this device keeps of the Index Snapshot pieces: the list of the latest
/// manifest it wrote or adopted, and which of its ranges the catalog has
/// changed in since (spec: FM-16).
///
/// Every catalog write — a replay, this device's own commit, a restore —
/// marks, with the write, the range each Entry Path it changed falls in, so
/// [`changed`](Self::changed) is what the next checkpoint has to cut afresh;
/// every other range is unchanged since the list was kept, and its piece can be
/// listed again as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPieces {
    /// The list, never empty: an Index keeping a list of no pieces answers as
    /// keeping none.
    pub list: KeptPieceList,
    /// The first path of each piece whose range the catalog has changed in
    /// since the list was kept.
    pub changed: BTreeSet<EntryPath>,
}
