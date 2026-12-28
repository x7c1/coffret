use coffret_logging::redact::PrivateValues;
use coffret_usecase::Missing;

use super::{authorization, DriveApi, FailedResponse, FileList};
use crate::answer_ceiling::MAX_LISTING_PAGE_LEN;
use crate::error::AppFolderDefect;
use crate::http::{HttpRequest, Method};

/// How many files a page of one of these listings asks for: the whole page
/// Drive gives.
///
/// Drive cuts a page and then applies the query to what it cut, so a page of
/// one can come back empty once for every file it had to look past. The page
/// size is therefore what decides how many empty pages can stand in front of
/// an answer.
pub const PAGE_SIZE: u32 = 1000;

/// One page of the files `query` selects, by id and name, carrying on from
/// `page`.
///
/// What the questions asked before there is a store over a folder read Drive's
/// listings through. The name is asked for because it is what each of them
/// decides by, and the continuation because a page can come back with nothing
/// on it and more to follow: only the absence of a token says a listing is over.
///
/// `query` may name nothing private: a refusal's evidence is kept as Drive sent
/// it (spec: EL-5), so a query is over the Library's own app folder, the
/// prefixes the format composes, or neither.
pub async fn listing_page(
    api: &DriveApi,
    operation: &'static str,
    query: &str,
    page: Option<&str>,
) -> Result<FileList, AppFolderDefect> {
    let page_size = PAGE_SIZE.to_string();
    let url = {
        let mut pairs = url::form_urlencoded::Serializer::new(String::new());
        pairs.extend_pairs([
            ("q", query),
            ("fields", "nextPageToken,files(id,name)"),
            ("pageSize", page_size.as_str()),
        ]);
        if let Some(token) = page {
            pairs.append_pair("pageToken", token);
        }
        format!("{}?{}", api.endpoints().files(), pairs.finish())
    };

    let response = api
        .send(|token| {
            let (header, value) = authorization(token);
            HttpRequest::new(Method::Get, &url)
                .with_header(header, value)
                // A page of a listing rather than one of the documents the
                // ordinary ceiling is for, and held against the same number
                // the port's own listing is.
                .within(MAX_LISTING_PAGE_LEN)
        })
        .await
        .map_err(AppFolderDefect::Call)?;
    if !response.is_success() {
        let cause = FailedResponse::read(response, operation, &PrivateValues::none())
            .await
            .into_error(Missing::Listing);
        return Err(AppFolderDefect::Call(cause));
    }

    let body = response
        .into_body()
        .into_bytes_within(MAX_LISTING_PAGE_LEN)
        .await
        .map_err(AppFolderDefect::Call)?;
    serde_json::from_slice(&body).map_err(AppFolderDefect::Answer)
}
