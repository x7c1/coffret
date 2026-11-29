use coffret_usecase::filter::{FilterAsk, LibraryFilter, MOST_FILTER_ROWS};
use tracing::debug;

use crate::error::Result;
use crate::open_library::OpenLibrary;

impl OpenLibrary {
    /// The rows a tree filtered by `ask` keeps, out of the catalog alone
    /// (spec: LA-40, LA-41, LA-42).
    ///
    /// Answered from [`filter_memory`](Self::filter_memory): a name is matched
    /// by a scan over the Entry Paths read and normalized once, on the first
    /// filter by a name since the catalog last changed, and the most recent
    /// books are read off the Index, which keeps each folder's newest deposit
    /// time. The same ask over an unchanged catalog is the answer before.
    /// Nothing of Storage is asked.
    pub async fn filter(&self, ask: &FilterAsk) -> Result<LibraryFilter> {
        let filter = self
            .filter_memory
            .filter(self.index.as_ref(), ask, MOST_FILTER_ROWS)
            .await?;
        debug!(
            operation = "filter",
            library = %self.library_id,
            total = filter.total,
            truncated = filter.truncated,
            "filtered the whole Library",
        );
        Ok(filter)
    }
}
