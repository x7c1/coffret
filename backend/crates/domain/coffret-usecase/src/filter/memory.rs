use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use coffret_model::IndexCheckpoint;
use tokio::sync::Mutex;

use super::{recent_filter, FilterAsk, KeptNames, LibraryFilter};
use crate::index::Index;
use crate::index_error::IndexResult;

/// What a filter keeps between requests over one open Library: the names
/// read and normalized once ([`KeptNames`]), and the last answer it gave.
///
/// Both stand for the catalog as it was when they were made, and both are
/// thrown away once it has changed. What says it has is the committed Library
/// state the Index stands at, its [`checkpoint`](Index::checkpoint): every
/// write of the catalog's Entries — a commit of this device's, a catch-up's
/// replay of a record, a restore of a Snapshot — moves it, and the catalog is
/// what the records up to it make of the Library, so two reads at one
/// checkpoint read one catalog. It is read off the Index on every request, a
/// single row, rather than counted by this process, because another process
/// over the same Index — a `sync` in a terminal beside a serving server —
/// changes the catalog without this one seeing the write.
///
/// The names are made on the first request that needs them, not when the
/// Library is opened, so opening it is no slower; a request that arrives
/// while they are being made waits for them rather than making a second copy.
/// A count of books alone needs no names: the n most recent are read off the
/// Index, which keeps each folder's newest deposit time
/// ([`Index::recent_books`]).
#[derive(Default)]
pub struct FilterMemory {
    kept: Mutex<Kept>,
    builds: AtomicUsize,
    scans: AtomicUsize,
}

/// What is kept, for the catalog at one checkpoint.
#[derive(Default)]
struct Kept {
    /// The checkpoint the rest stands for: `None` before anything is kept,
    /// `Some(None)` for an Index at no committed state, which holds no Entry.
    at: Option<Option<IndexCheckpoint>>,
    names: Option<Arc<KeptNames>>,
    answer: Option<(FilterAsk, LibraryFilter)>,
}

impl FilterMemory {
    /// The rows a tree filtered by `ask` keeps, no more than `limit` of them,
    /// as [`filter_library`](super::filter_library) over every Entry of
    /// `index` answers (spec: LA-40, LA-41, LA-42).
    ///
    /// The same ask at the same checkpoint is answered with the answer before,
    /// without a scan; one remembered answer is enough for what asks again —
    /// an explorer re-listing while a filter is on.
    pub async fn filter(
        &self,
        index: &dyn Index,
        ask: &FilterAsk,
        limit: usize,
    ) -> IndexResult<LibraryFilter> {
        // Read before the catalog is: a commit landing between the two leaves
        // what is kept tagged with the older checkpoint, so the next request
        // makes it again, rather than tagging an older catalog as the newer.
        let at = index.checkpoint().await?;
        let mut kept = self.kept.lock().await;
        if kept.at.as_ref() != Some(&at) {
            *kept = Kept {
                at: Some(at),
                ..Kept::default()
            };
        }
        if let Some((asked, answer)) = &kept.answer {
            if asked == ask {
                return Ok(answer.clone());
            }
        }

        let answer = match (ask.name(), ask.recent()) {
            (None, Some(n)) => {
                let books = index.recent_books(n.get()).await?;
                self.scans.fetch_add(1, Ordering::Relaxed);
                recent_filter(
                    books.iter().map(|book| {
                        let book = book.as_recent();
                        (book.folder, book.deposited_at)
                    }),
                    limit,
                )
            }
            _ => {
                let names = match &kept.names {
                    Some(names) => Arc::clone(names),
                    None => {
                        let names = Arc::new(Self::build(index).await?);
                        self.builds.fetch_add(1, Ordering::Relaxed);
                        kept.names = Some(Arc::clone(&names));
                        names
                    }
                };
                self.scans.fetch_add(1, Ordering::Relaxed);
                let ask = ask.clone();
                tokio::task::spawn_blocking(move || names.filter(&ask, limit))
                    .await
                    .expect("a scan over the kept names does not panic")
            }
        };
        kept.answer = Some((ask.clone(), answer.clone()));
        Ok(answer)
    }

    /// Reads every Entry Path and every book off `index`, and normalizes them.
    async fn build(index: &dyn Index) -> IndexResult<KeptNames> {
        let entries = index.entries_under(None).await?;
        let books = index.recent_books(usize::MAX).await?;
        let names = tokio::task::spawn_blocking(move || {
            KeptNames::of(
                entries.iter().map(|location| location.path().as_str()),
                books.iter().map(|book| {
                    let book = book.as_recent();
                    (book.folder, book.deposited_at)
                }),
            )
        })
        .await
        .expect("normalizing the Entry Paths does not panic");
        tracing::debug!(
            operation = "filter",
            entries = names.len(),
            "kept every Entry Path, normalized, for the filter"
        );
        Ok(names)
    }

    /// How many times the names have been read and normalized: once, and
    /// once more after each change of the catalog a name was asked after.
    pub fn builds(&self) -> usize {
        self.builds.load(Ordering::Relaxed)
    }

    /// How many asks were answered by a scan or a read of the books, rather
    /// than with the answer remembered.
    pub fn scans(&self) -> usize {
        self.scans.load(Ordering::Relaxed)
    }
}
