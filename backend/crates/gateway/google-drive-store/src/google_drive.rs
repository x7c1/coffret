use std::ops::Range;
use std::sync::Arc;

use async_trait::async_trait;
use coffret_logging::redact::{self, PrivateValues};
use coffret_usecase::{
    ByteStream, CommitSlot, Error, Missing, ObjectInfo, ObjectPage, ObjectRef, ObjectStore,
    PageToken, Result, UploadedObject,
};
use serde_json::json;
use tracing::{info, warn};

use crate::answer_ceiling::{MAX_DOCUMENT_LEN, MAX_LISTING_PAGE_LEN};
use crate::api::{
    authorization, live_files_query, name_prefixes_query, name_query, DriveApi, Endpoints,
    FailedResponse, FileList, FileResource, GeneratedIds, LIST_FIELDS,
};
use crate::error::UnreadableAnswer;
use crate::http::{HttpRequest, HttpResponse, HttpTransport, Method};
use crate::oauth::AccessTokens;
use crate::settings::DriveSettings;
use crate::upload;

/// A Library kept in a Google Drive folder.
///
/// Drive names files by an identifier it mints rather than by their name, which
/// is what makes the commit slot real here: `files.generateIds` reserves an
/// identifier, and the create that names it either lands or finds it taken.
/// Both halves of the port's removal are Drive's own — its trash and its
/// permanent delete — so nothing has to be simulated.
///
/// The grant asked for is `drive.file` and nothing else, so this reaches only
/// the files coffret itself created. The transport and the token source are
/// constructor arguments, which is what lets the retry and integrity behaviour
/// be tested without a Google account.
///
/// Nothing this store is configured with is private: the folder it works in is
/// one Drive minted the id of, the files in it are named by ids Drive minted
/// too, and the app folder's own `coffret-<library id>` name is permitted
/// evidence (spec: EL-5). So every refusal read here declares
/// [`PrivateValues::none`] — an empty set rather than no set, so that a call
/// which *is* pointed at a folder somebody chose cannot be added without saying
/// so. The one call that is, [`create_app_folder`](crate::create_app_folder),
/// comes before there is a store at all and lives outside this type.
pub struct GoogleDrive {
    api: DriveApi,
    settings: DriveSettings,
}

impl GoogleDrive {
    /// Takes a transport, a source of access tokens, and the folder to work in.
    pub fn new(
        transport: Arc<dyn HttpTransport>,
        tokens: Arc<dyn AccessTokens>,
        settings: DriveSettings,
    ) -> Self {
        Self {
            api: DriveApi::new(transport, tokens, Endpoints::default()),
            settings,
        }
    }

    /// The metadata a create carries: where the file goes, and what it is called.
    fn metadata(&self, name: &str, id: Option<&str>) -> serde_json::Value {
        let mut metadata = json!({
            "name": name,
            "parents": [self.settings.folder_id()],
        });
        if let Some(id) = id {
            metadata["id"] = json!(id);
        }
        metadata
    }

    /// Reads a JSON answer, or turns a refusal into one of the port's errors.
    ///
    /// The ceiling is the caller's, because it is the caller that knows which
    /// document it asked Drive for: a resource of a handful of named fields is
    /// not a page of a listing. An answer declaring more than the document can
    /// be is refused before a byte of it is held — Drive's declaration is
    /// Drive's, and this build has authenticated nothing at this point
    /// (see [`answer_ceiling`](crate::answer_ceiling)).
    async fn read_json<T: serde::de::DeserializeOwned>(
        response: HttpResponse,
        operation: &'static str,
        missing: Missing,
        ceiling: u64,
    ) -> Result<T> {
        if !response.is_success() {
            return Err(
                FailedResponse::read(response, operation, &PrivateValues::none())
                    .await
                    .into_error(missing),
            );
        }

        let body = response.into_body().into_bytes_within(ceiling).await?;
        serde_json::from_slice(&body).map_err(|error| {
            // An answer this build cannot read is the API having changed, or
            // something answering in its place. Neither is visible from the
            // error the caller gets, so the answer itself is what is kept.
            warn!(
                operation,
                detail = %error,
                body = %redact::body_without(&body, &PrivateValues::none()),
                "Storage answered with something this build cannot read"
            );
            UnreadableAnswer::new(format!("answer for {:?}", missing.subject()), error).into_port()
        })
    }

    /// One page of the files that answer `query`, resuming from `page`.
    ///
    /// Drive applies a query to each page it cuts, so a page can come back
    /// empty with a token to carry on from, and a token resumes only the query
    /// that issued it.
    async fn list_page(
        &self,
        operation: &'static str,
        query: &str,
        page: Option<&PageToken>,
    ) -> Result<ObjectPage> {
        // Built and finished in one go: the query builder borrows, and holding
        // it across the call below would tie the request's lifetime to it.
        let url = {
            let mut pairs = url::form_urlencoded::Serializer::new(String::new());
            let page_size = self.settings.page_size().to_string();
            pairs.extend_pairs([
                ("q", query),
                ("fields", LIST_FIELDS),
                ("pageSize", page_size.as_str()),
                // Ordering is not part of the port's contract, but a stable one
                // is what keeps a page boundary from moving under a walk.
                ("orderBy", "name"),
            ]);
            if let Some(token) = page {
                pairs.append_pair("pageToken", token.as_str());
            }
            format!("{}?{}", self.api.endpoints().files(), pairs.finish())
        };

        let response = self
            .api
            .send(|token| {
                let (header, value) = authorization(token);
                HttpRequest::new(Method::Get, &url)
                    .with_header(header, value)
                    // The one answer this gateway asks for that is not a single
                    // document: a page holds as many files as the page size.
                    .within(MAX_LISTING_PAGE_LEN)
            })
            .await?;

        let listing: FileList =
            Self::read_json(response, operation, Missing::Listing, MAX_LISTING_PAGE_LEN).await?;
        // One entry Drive described with something the port cannot report
        // refuses the whole page: a walk that dropped it would report a
        // Library with one object fewer than Storage holds, which is the
        // answer recovery reads as the object never having been written.
        let objects = listing
            .files
            .iter()
            .map(FileResource::to_object_info)
            .collect::<Result<Vec<_>>>()?;

        Ok(match listing.next_page_token {
            Some(token) => ObjectPage::resumable(objects, PageToken::new(token)),
            None => ObjectPage::last(objects),
        })
    }

    /// Whether a file is still there.
    async fn exists(&self, operation: &'static str, id: &str) -> Result<bool> {
        let url = format!("{}?fields=id", self.api.endpoints().file(id));
        let response = self
            .api
            .send(|token| {
                let (header, value) = authorization(token);
                HttpRequest::new(Method::Get, &url).with_header(header, value)
            })
            .await?;

        if response.status() == 404 {
            return Ok(false);
        }
        if !response.is_success() {
            return Err(
                FailedResponse::read(response, operation, &PrivateValues::none())
                    .await
                    .into_object_error(id),
            );
        }
        Ok(true)
    }
}

/// How many pages a lookup of one name reads before it calls the listing
/// broken.
///
/// A page holds as many files as the page size, and the files under one name
/// are the few copies a repeated write leaves, so a lookup ends on its first
/// page; reaching the bound means a provider handing back a token that makes
/// no progress, not a name with that many copies.
const MAX_LOOKUP_PAGES: usize = 1_000;

/// Checks a name is one Drive can store.
fn validate(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::Unsupported {
            detail: "an object name cannot be empty".to_owned(),
            source: None,
        });
    }
    Ok(())
}

/// The `Range` header for a half-open byte range.
///
/// HTTP ranges are inclusive at both ends, so the last byte asked for is one
/// before the end of the range.
fn range_header(range: &Range<u64>) -> Result<String> {
    if range.is_empty() {
        return Err(Error::Unsupported {
            detail: format!("an empty byte range asks for no bytes: {range:?}"),
            source: None,
        });
    }
    Ok(format!("bytes={}-{}", range.start, range.end - 1))
}

#[async_trait]
impl ObjectStore for GoogleDrive {
    async fn put(&self, name: &str, body: ByteStream) -> Result<UploadedObject> {
        validate(name)?;
        upload::create(
            &self.api,
            "put",
            name,
            self.metadata(name, None),
            body,
            FailedResponse::into_object_error,
        )
        .await
    }

    async fn reserve_create(&self, name: &str) -> Result<CommitSlot> {
        validate(name)?;
        let url = format!(
            "{}/generateIds?count=1&space=drive",
            self.api.endpoints().files()
        );

        let response = self
            .api
            .send(|token| {
                let (header, value) = authorization(token);
                HttpRequest::new(Method::Get, &url).with_header(header, value)
            })
            .await?;

        // A 404 here is Drive answering about its own identifier-minting
        // endpoint, which names nothing of this Library's: there is no slot to
        // report missing, because the call was the one that would have made
        // one.
        let generated: GeneratedIds = Self::read_json(
            response,
            "reserve_create",
            Missing::Endpoint,
            MAX_DOCUMENT_LEN,
        )
        .await?;
        let id = generated.ids.into_iter().next().ok_or_else(|| {
            warn!(
                operation = "reserve_create",
                "Storage answered the mint of an identifier with none"
            );
            Error::MalformedResponse {
                detail: "Storage minted no identifier for the commit slot".to_owned(),
                source: None,
            }
        })?;

        // The name rides along with the minted identifier: Drive's exclusion is
        // on the identifier alone, and carrying the name here is what keeps one
        // reservation from being consumed under two names on the stores whose
        // exclusion is on the name (spec: CP-2).
        Ok(CommitSlot::provider_id(name, id))
    }

    // A pre-minted id whose file has since been purged is burned: Drive accepts
    // the resumable session for it and refuses the upload's final request with
    // `400 invalid` on `fileId` (observed 2026-08-23; `tests/pre_minted_id_reuse.rs`
    // pins it). That surfaces as `Rejected`, not `AlreadyExists`, and only after
    // the body was sent — which is what the head re-read before a slot is
    // consumed (spec: CP-16) spares a late writer.

    async fn put_if_absent(&self, slot: &CommitSlot, body: ByteStream) -> Result<ObjectRef> {
        let id = slot.require_provider_id()?;
        let name = slot.name();

        upload::create(
            &self.api,
            "put_if_absent",
            name,
            self.metadata(name, Some(id)),
            body,
            FailedResponse::into_conditional_create_error,
        )
        .await
        .map(|uploaded| uploaded.object_ref)
    }

    fn object_at(&self, slot: &CommitSlot) -> Result<ObjectRef> {
        // Drive names files by the identifier it minted, which is the one the
        // create passed, so the slot names its object without a lookup — and
        // without a lookup by name, which on Drive could answer with a
        // different file of the same name.
        Ok(ObjectRef::new(slot.require_provider_id()?))
    }

    async fn get(&self, object: &ObjectRef, range: Option<Range<u64>>) -> Result<ByteStream> {
        let id = object.as_str();
        let url = format!("{}?alt=media", self.api.endpoints().file(id));
        let range = match &range {
            Some(range) => Some(range_header(range)?),
            None => None,
        };

        let response = self
            .api
            .send(|token| {
                let (header, value) = authorization(token);
                // The one call whose answer is not a document, and so the one
                // that has to say so: what holds a Container is the reckoning of
                // whoever drains the stream — a control object's format ceiling,
                // a fetch that never holds one at all — and never a ceiling
                // meant for JSON (see [`answer_ceiling`](crate::answer_ceiling)).
                let request = HttpRequest::new(Method::Get, &url)
                    .with_header(header, value)
                    .answering_object_bytes();
                match &range {
                    Some(range) => request.with_header("range", range),
                    None => request,
                }
            })
            .await?;

        if !response.is_success() {
            return Err(
                FailedResponse::read(response, "get", &PrivateValues::none())
                    .await
                    .into_object_error(id),
            );
        }
        Ok(response.into_body())
    }

    async fn list(&self, page: Option<&PageToken>) -> Result<ObjectPage> {
        let query = live_files_query(self.settings.folder_id());
        self.list_page("list", &query, page).await
    }

    async fn list_by_prefix(&self, prefix: &str, page: Option<&PageToken>) -> Result<ObjectPage> {
        // The empty prefix starts every name, and a clause asking for names
        // that contain nothing is one nobody has seen Drive answer, so it asks
        // for the whole listing instead.
        let query = match prefix {
            "" => live_files_query(self.settings.folder_id()),
            _ => name_prefixes_query(self.settings.folder_id(), &[prefix]),
        };
        let mut listed = self.list_page("list_by_prefix", &query, page).await?;
        // Drive's `contains` on a name matches from the start of any word of
        // it, so `head-` also answers with a name that has `head-` after some
        // punctuation further in. The query narrows what Drive sends; this is
        // what decides it, so a caller is handed only the names that really
        // start with the prefix. A page this leaves empty still carries its
        // token, which is the paging contract's own. What it cannot do is
        // bring back a name the query left out: that the narrowed listing
        // holds every name, one created a moment ago included, is observed for
        // `head-`, `idx-` and `key-`, and asked for `piece-` as well
        // (`tests/narrowed_listing_after_create.rs`),
        // and the conformance suite holds it to a prefix ending inside a word.
        listed
            .objects
            .retain(|object| object.name.starts_with(prefix));
        Ok(listed)
    }

    async fn objects_named(&self, name: &str) -> Result<Vec<ObjectInfo>> {
        validate(name)?;
        let query = name_query(self.settings.folder_id(), name);
        let mut found = Vec::new();
        let mut token = None;
        let mut pages = 0;
        loop {
            let page = self
                .list_page("objects_named", &query, token.as_ref())
                .await?;
            // `=` compares the whole name, so this keeps everything; it is here
            // so that what this answers with is decided by the port's terms
            // rather than by Drive's reading of a query.
            found.extend(
                page.objects
                    .into_iter()
                    .filter(|object| object.name == name),
            );
            pages += 1;
            match page.next {
                None => break,
                Some(_) if pages >= MAX_LOOKUP_PAGES => {
                    return Err(Error::ListingPastCap {
                        pages,
                        source: None,
                    })
                }
                Some(next) => token = Some(next),
            }
        }
        // Names are not unique here, so every live file under the name is an
        // answer; which of several is the one that counts is the caller's to
        // say (see the port), and so is whether several are worth a warning.
        Ok(found)
    }

    async fn trash(&self, object: &ObjectRef) -> Result<()> {
        let id = object.as_str();
        let url = format!("{}?fields=id", self.api.endpoints().file(id));
        let trashed = json!({ "trashed": true });

        let response = self
            .api
            .send(|token| {
                let (header, value) = authorization(token);
                HttpRequest::new(Method::Patch, &url)
                    .with_header(header, value)
                    .with_json(&trashed)
            })
            .await?;

        if response.is_success() {
            Ok(())
        } else {
            Err(
                FailedResponse::read(response, "trash", &PrivateValues::none())
                    .await
                    .into_object_error(id),
            )
        }
    }

    async fn purge(&self, object: &ObjectRef) -> Result<()> {
        let id = object.as_str();
        let url = self.api.endpoints().file(id);

        let response = self
            .api
            .send(|token| {
                let (header, value) = authorization(token);
                HttpRequest::new(Method::Delete, &url).with_header(header, value)
            })
            .await?;

        // Deleting something already gone is what an interrupted rotation does
        // when it is run again, and it has to be a no-op rather than an error
        // that stalls the retry.
        if !response.is_success() && response.status() != 404 {
            return Err(
                FailedResponse::read(response, "purge", &PrivateValues::none())
                    .await
                    .into_object_error(id),
            );
        }

        // Read back: a rotation is only complete once the old-epoch objects are
        // really gone, so an unconfirmed deletion is a failure.
        if self.exists("purge", id).await? {
            return Err(Error::NotPurged {
                object: id.to_owned(),
            });
        }

        // Irreversible, and the step a Master Key rotation is judged on, so the
        // fact that it happened is ordinary progress worth keeping. The name is
        // Drive's own identifier: opaque, and no part of the Library it belongs
        // to.
        info!(operation = "purge", object = id, "purged an object");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_open_range_becomes_an_inclusive_header() {
        assert_eq!(range_header(&(10..20)).unwrap(), "bytes=10-19");
    }

    #[test]
    fn an_empty_range_is_refused_rather_than_sent() {
        assert!(matches!(
            range_header(&(10..10)),
            Err(Error::Unsupported { .. })
        ));
    }
}
