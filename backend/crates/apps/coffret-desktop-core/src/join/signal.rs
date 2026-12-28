/// What a window or the shell has told the join under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Signal {
    /// Nothing yet.
    None,
    /// The notice was read: go on and open the Library.
    Acknowledged,
    /// Give it up.
    Cancelled,
}
