use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use coffret_usecase::ByteStream;
use google_drive_store::http::{HttpRequest, HttpResponse, TransportError};
use google_drive_store::HttpTransport;

use super::answer::answer_to;
use super::StubFolder;

/// A Drive holding some app folders, for whoever asks.
///
/// A clone is the same Drive: what was asked of either is in [`calls`] of both,
/// so a case hands one to a device and keeps the other to read.
///
/// [`calls`]: Self::calls
#[derive(Clone)]
pub struct StubDrive {
    folders: Arc<[StubFolder]>,
    /// How many folders one page of a listing across the account holds.
    page_size: usize,
    calls: Arc<Mutex<Vec<String>>>,
}

impl StubDrive {
    /// A Drive holding `folders`, which it lists in that order.
    pub fn of(folders: impl IntoIterator<Item = StubFolder>) -> Self {
        Self {
            folders: folders.into_iter().collect(),
            page_size: usize::MAX,
            calls: Arc::default(),
        }
    }

    /// The same Drive, listing its folders `page_size` at a time.
    pub fn in_pages_of(mut self, page_size: usize) -> Self {
        assert!(page_size > 0, "a page that holds nothing never ends");
        self.page_size = page_size;
        self
    }

    /// Every URL the Drive was asked at so far.
    pub fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether the folders of the account were ever listed.
    pub fn listed_the_account(&self) -> bool {
        self.calls().iter().any(|url| url.contains("mimeType"))
    }

    pub(super) fn folders(&self) -> &[StubFolder] {
        &self.folders
    }

    pub(super) fn page_size(&self) -> usize {
        self.page_size
    }
}

impl From<StubFolder> for StubDrive {
    fn from(folder: StubFolder) -> Self {
        Self::of([folder])
    }
}

#[async_trait]
impl HttpTransport for StubDrive {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request.url.clone());
        let (status, body) = answer_to(self, &request);
        Ok(HttpResponse::new(
            status,
            vec![("content-type".to_owned(), "application/json".to_owned())],
            ByteStream::from(body),
        ))
    }
}
