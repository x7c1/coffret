use coffret_model::EntryPath;

use super::{is_boundary, PiecePolicy};

/// The boundary rule as a stream: Entries go in, in Entry Path order, and a
/// piece's worth comes out each time the rule ends one (spec: FM-16).
///
/// Generic over what is cut, so that the rule is one piece of code whether it
/// cuts the catalog's Entries or a test's paths.
#[derive(Debug)]
pub struct Cutter<T> {
    policy: PiecePolicy,
    open: Vec<T>,
}

impl<T> Cutter<T> {
    /// A cutter at the start of a piece.
    pub fn new(policy: PiecePolicy) -> Self {
        Self {
            policy,
            open: Vec::new(),
        }
    }

    /// Takes `item`, whose Entry Path `path` reads off it, and answers with
    /// the piece it ends, where it ends one.
    pub fn push(&mut self, item: T, path: impl Fn(&T) -> &EntryPath) -> Option<Vec<T>> {
        let ends = {
            let held = self.open.len() + 1;
            held >= self.policy.max_entries.max(1)
                || (held >= self.policy.min_entries
                    && is_boundary(path(&item), self.policy.boundary_divisor))
        };
        self.open.push(item);
        ends.then(|| std::mem::take(&mut self.open))
    }

    /// Whether the next item starts a piece: nothing is held since the last
    /// cut.
    pub fn is_idle(&self) -> bool {
        self.open.is_empty()
    }

    /// The last piece, ended by the end of what is cut, where anything is held
    /// since the last cut.
    pub fn finish(self) -> Option<Vec<T>> {
        (!self.open.is_empty()).then_some(self.open)
    }
}

/// `items`, in Entry Path order, cut whole by `policy` from a piece's start.
pub fn cut<T>(
    items: impl IntoIterator<Item = T>,
    path: impl Fn(&T) -> &EntryPath,
    policy: PiecePolicy,
) -> Vec<Vec<T>> {
    let mut cutter = Cutter::new(policy);
    let mut pieces = Vec::new();
    for item in items {
        pieces.extend(cutter.push(item, &path));
    }
    pieces.extend(cutter.finish());
    pieces
}
