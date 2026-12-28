//! Finding the folders of an account a Library may live in, for a device that
//! was told of none.
//!
//! What [`read_app_folder_name`](crate::read_app_folder_name) is to a device
//! handed a folder's id, this is to one holding nothing but a Recovery Code: the
//! `coffret-` prefix of an app folder's name exists so that it can be listed
//! (spec: FM-18). It says which folders there are and nothing about whose they
//! are. That is decided by what opens under the code's Master Key, which is the
//! layer above's to ask of each of them.

use std::sync::Arc;

use tracing::info;

use crate::api::{app_folders_query, listing_page, DriveApi, Endpoints};
use crate::app_folder::AppFolder;
use crate::error::{AppFolderDefect, Error, Result};
use crate::http::HttpTransport;
use crate::oauth::AccessTokens;

/// What the call is recorded and reported as.
const OPERATION: &str = "list_app_folders";

/// How many pages this listing may take before the walk is given up.
///
/// An account holds a handful of Libraries, so the pages that count are the
/// empty ones Drive hands back for the files it filtered out. The bound is the
/// one [`check_any_head_or_snapshot`](crate::check_any_head_or_snapshot) keeps,
/// for its reason: past a thousand round trips the walk is waiting on something
/// that is making no progress.
const MAX_PAGES: usize = 1_000;

/// Every folder the grant reaches whose name may be an app folder's, in the
/// order Drive lists them.
///
/// Wherever they sit in the account, and none that is in the trash. Every page
/// is followed to the end of the listing, because a Library left on a page that
/// was not read would be reported as one that is not there. The names are as
/// Drive spells them, and one that is not `coffret-<library id>` may be among
/// them: Drive's `contains` narrows the listing and does not decide it.
///
/// # Errors
///
/// [`Error::AppFoldersNotListed`] where Drive did not answer, answered with
/// something that is not a listing or with a folder it left without an id or a
/// name, or never said the listing was over. Never a shorter list: a caller
/// reading one as the whole would say of a Library that it is not there.
pub async fn list_app_folders(
    transport: Arc<dyn HttpTransport>,
    tokens: Arc<dyn AccessTokens>,
) -> Result<Vec<AppFolder>> {
    let not_listed = |cause| Error::AppFoldersNotListed { cause };

    let api = DriveApi::new(transport, tokens, Endpoints::default());
    let query = app_folders_query();
    let mut folders = Vec::new();
    let mut page: Option<String> = None;
    let mut pages: usize = 0;
    loop {
        let listing = listing_page(&api, OPERATION, &query, page.as_deref())
            .await
            .map_err(not_listed)?;
        for file in listing.files {
            let described = file
                .to_object_info()
                .map_err(|cause| not_listed(AppFolderDefect::Call(cause)))?;
            folders.push(AppFolder {
                id: described.object_ref.as_str().to_owned(),
                name: described.name,
            });
        }
        pages += 1;
        match listing.next_page_token {
            Some(_) if pages >= MAX_PAGES => {
                return Err(not_listed(AppFolderDefect::UnendingListing { pages }))
            }
            Some(token) => page = Some(token),
            None => break,
        }
    }

    // A count and no name: a person may call a folder of theirs anything that
    // starts this way (spec: EL-1).
    info!(
        operation = OPERATION,
        folders = folders.len(),
        "listed the folders a Library may live in"
    );
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    use coffret_logging::testing::CapturedLogs;
    use tracing::Level;

    use crate::http::{Method, RecordedRequest, StubAnswer, StubTransport};
    use crate::test_support::CountingTokens;

    /// What `request` carries as the parameter `name`.
    fn parameter(request: &RecordedRequest, name: &str) -> Option<String> {
        url::Url::parse(&request.url)
            .expect("a listing is addressed at a URL")
            .query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }

    fn page(folders: &[(&str, &str)], next: Option<&str>) -> StubAnswer {
        let files: Vec<_> = folders
            .iter()
            .map(|(id, name)| serde_json::json!({ "id": id, "name": name }))
            .collect();
        let mut page = serde_json::json!({ "files": files });
        if let Some(next) = next {
            page["nextPageToken"] = serde_json::json!(next);
        }
        StubAnswer::json(200, &page.to_string())
    }

    // FM-18: every page is read, an empty one among them, and what is asked for
    // is folders alone, none of them in the trash, under no parent.
    #[tokio::test]
    async fn every_page_of_the_folders_not_in_the_trash_is_listed() {
        let transport = StubTransport::new([
            page(&[("f-1", "coffret-0123456789abcdef")], Some("second")),
            page(&[], Some("third")),
            page(&[("f-2", "coffret-photos")], None),
        ]);
        let logs = CapturedLogs::capture();

        let folders = list_app_folders(transport.clone(), CountingTokens::new())
            .await
            .expect("Drive answered every page");

        let named = |id: &str, name: &str| AppFolder {
            id: id.to_owned(),
            name: name.to_owned(),
        };
        assert_eq!(
            folders,
            [
                named("f-1", "coffret-0123456789abcdef"),
                named("f-2", "coffret-photos"),
            ]
        );
        for (index, token) in [None, Some("second"), Some("third")]
            .into_iter()
            .enumerate()
        {
            let request = transport.request(index);
            assert!(matches!(request.method, Method::Get));
            assert_eq!(
                parameter(&request, "q").as_deref(),
                Some(
                    "mimeType = 'application/vnd.google-apps.folder' and trashed = false \
                     and name contains 'coffret-'"
                ),
            );
            assert_eq!(parameter(&request, "pageToken").as_deref(), token);
        }
        assert_eq!(logs.only(Level::INFO).number("folders"), 2);
        logs.assert_free_of(&["coffret-photos"]);
    }

    // A page that was not read may hold the Library, so nothing is reported
    // rather than what was read so far.
    #[tokio::test]
    async fn a_page_that_is_refused_ends_the_listing() {
        let transport = StubTransport::new([
            page(&[("f-1", "coffret-0123456789abcdef")], Some("second")),
            StubAnswer::json(403, r#"{"error":{"code":403,"message":"No."}}"#),
        ]);

        let refused = list_app_folders(transport, CountingTokens::new())
            .await
            .expect_err("half a listing is not one");
        assert!(
            matches!(
                refused,
                Error::AppFoldersNotListed {
                    cause: AppFolderDefect::Call(coffret_usecase::Error::PermissionDenied { .. })
                }
            ),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn a_folder_listed_without_a_name_is_an_answer_this_build_cannot_read() {
        let transport = StubTransport::new([StubAnswer::json(200, r#"{"files":[{"id":"f-1"}]}"#)]);
        let refused = list_app_folders(transport, CountingTokens::new())
            .await
            .expect_err("a folder with no name says nothing of a Library");
        assert!(
            matches!(refused, Error::AppFoldersNotListed { .. }),
            "{refused:?}"
        );
    }

    // A provider that never ends the listing leaves the join refused rather
    // than waiting.
    #[tokio::test]
    async fn a_listing_that_never_ends_is_given_up() {
        let endless = (0..MAX_PAGES).map(|_| page(&[], Some("again")));
        let refused = list_app_folders(StubTransport::new(endless), CountingTokens::new())
            .await
            .expect_err("the listing never ended");
        assert!(
            matches!(
                refused,
                Error::AppFoldersNotListed {
                    cause: AppFolderDefect::UnendingListing { pages: MAX_PAGES }
                }
            ),
            "{refused:?}"
        );
    }
}
