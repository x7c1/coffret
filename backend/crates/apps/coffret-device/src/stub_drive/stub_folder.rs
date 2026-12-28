use std::sync::Arc;

use async_trait::async_trait;
use coffret_usecase::ByteStream;
use google_drive_store::http::{HttpRequest, HttpResponse, TransportError};
use google_drive_store::HttpTransport;

use super::answer::answer_to;
use crate::device_settings::{DeviceSettings, ProviderSettings};

/// A Drive holding one app folder, whose objects are the ones the loopback
/// bucket holds under a prefix.
pub struct StubFolder {
    /// The id Drive minted for the folder.
    id: String,
    /// The folder's name, which says which Library it holds (spec: FM-18).
    name: String,
    /// The bucket and the prefix its objects are kept under there.
    under: String,
}

impl StubFolder {
    /// The Library `settings` say is in the loopback bucket, as a Drive holding
    /// it in the folder `id` would.
    ///
    /// # Panics
    ///
    /// If `settings` are not an S3 Library's.
    pub fn holding(id: &str, settings: &DeviceSettings) -> Arc<Self> {
        let ProviderSettings::S3 { bucket, prefix, .. } = &settings.provider else {
            panic!("a stub Drive holds what the loopback bucket does");
        };
        let name = prefix
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        Arc::new(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            under: format!("{bucket}/{prefix}"),
        })
    }

    /// A Drive holding the folder `id`, called `name`, with nothing in it.
    pub fn empty(id: &str, name: &str) -> Arc<Self> {
        Arc::new(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            // No bucket is called this, so nothing is ever found under it.
            under: format!("an empty Drive folder/{id}/"),
        })
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn under(&self) -> &str {
        &self.under
    }
}

#[async_trait]
impl HttpTransport for StubFolder {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let (status, body) = answer_to(self, &request);
        Ok(HttpResponse::new(
            status,
            vec![("content-type".to_owned(), "application/json".to_owned())],
            ByteStream::from(body),
        ))
    }
}
