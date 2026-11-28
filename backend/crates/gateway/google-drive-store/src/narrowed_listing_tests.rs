//! What the store asks Drive for when a listing is narrowed or a name looked
//! up, and what it keeps of the answer.

use coffret_usecase::{Error, ObjectStore, PageToken};

use crate::http::StubAnswer;
use crate::test_support::scripted_drive;

/// The `q` a recorded request asked Drive, decoded.
fn query_of(url: &str) -> String {
    let (_, pairs) = url
        .split_once('?')
        .expect("a listing carries a query string");
    url::form_urlencoded::parse(pairs.as_bytes())
        .find(|(key, _)| key == "q")
        .map(|(_, value)| value.into_owned())
        .expect("a listing asks Drive a query")
}

/// The value of one parameter of a recorded request, decoded.
fn param_of(url: &str, name: &str) -> Option<String> {
    let (_, pairs) = url.split_once('?')?;
    url::form_urlencoded::parse(pairs.as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

#[tokio::test]
async fn a_listing_by_prefix_asks_for_names_containing_it_in_the_folder() {
    let (store, transport, _) = scripted_drive([StubAnswer::json(200, r#"{"files":[]}"#)]);

    store.list_by_prefix("head-", None).await.unwrap();

    assert_eq!(
        query_of(&transport.request(0).url),
        "'folder-1' in parents and trashed = false and (name contains 'head-')"
    );
}

// Drive's `contains` matches from the start of any word of a name, so it can
// answer `head-` with a name that only has it further in. What the port hands
// on is decided here, not by Drive.
#[tokio::test]
async fn a_listing_by_prefix_keeps_only_the_names_that_start_with_it() {
    let (store, _, _) = scripted_drive([StubAnswer::json(
        200,
        r#"{"files":[
            {"id":"file-1","name":"head-1.cfrt"},
            {"id":"file-2","name":"stray-head-1.cfrt"},
            {"id":"file-3","name":"x.head-2.cfrt"},
            {"id":"file-4","name":"head-10.cfrt"}
        ]}"#,
    )]);

    let page = store.list_by_prefix("head-", None).await.unwrap();

    let names: Vec<&str> = page.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["head-1.cfrt", "head-10.cfrt"]);
    assert_eq!(page.next, None);
}

// A page whose every file the filter drops is still a page of the walk: the
// token is what says the listing goes on, and dropping it would end the walk
// before the matching names on the next page.
#[tokio::test]
async fn a_page_the_filter_empties_still_carries_its_token() {
    let (store, transport, _) = scripted_drive([
        StubAnswer::json(
            200,
            r#"{"files":[{"id":"file-1","name":"stray-head-1.cfrt"}],"nextPageToken":"page-2"}"#,
        ),
        StubAnswer::json(200, r#"{"files":[{"id":"file-2","name":"head-1.cfrt"}]}"#),
    ]);

    let first = store.list_by_prefix("head-", None).await.unwrap();
    assert!(first.objects.is_empty(), "found {:?}", first.objects);
    assert_eq!(first.next, Some(PageToken::new("page-2")));

    let second = store
        .list_by_prefix("head-", first.next.as_ref())
        .await
        .unwrap();
    let names: Vec<&str> = second.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["head-1.cfrt"]);
    assert_eq!(
        param_of(&transport.request(1).url, "pageToken").as_deref(),
        Some("page-2")
    );
    assert_eq!(
        query_of(&transport.request(1).url),
        query_of(&transport.request(0).url),
        "a token resumes the query that issued it"
    );
}

#[tokio::test]
async fn the_empty_prefix_asks_for_the_whole_listing() {
    let (store, transport, _) = scripted_drive([StubAnswer::json(200, r#"{"files":[]}"#)]);

    store.list_by_prefix("", None).await.unwrap();

    assert_eq!(
        query_of(&transport.request(0).url),
        "'folder-1' in parents and trashed = false"
    );
}

#[tokio::test]
async fn a_lookup_asks_for_the_whole_name_in_the_folder() {
    let (store, transport, _) = scripted_drive([StubAnswer::json(200, r#"{"files":[]}"#)]);

    let found = store.objects_named("head-1.cfrt").await.unwrap();

    assert!(found.is_empty());
    assert_eq!(
        query_of(&transport.request(0).url),
        "'folder-1' in parents and trashed = false and name = 'head-1.cfrt'"
    );
}

// Names are not unique on Drive, so two files under one name are both the
// answer, across pages too, and a file under another name is neither.
#[tokio::test]
async fn a_lookup_answers_with_every_file_under_the_name() {
    let (store, transport, _) = scripted_drive([
        StubAnswer::json(
            200,
            r#"{"files":[{"id":"file-1","name":"head-1.cfrt"}],"nextPageToken":"page-2"}"#,
        ),
        StubAnswer::json(
            200,
            r#"{"files":[
                {"id":"file-2","name":"head-1.cfrt"},
                {"id":"file-3","name":"head-10.cfrt"}
            ]}"#,
        ),
    ]);

    let found = store.objects_named("head-1.cfrt").await.unwrap();

    let ids: Vec<&str> = found.iter().map(|o| o.object_ref.as_str()).collect();
    assert_eq!(ids, ["file-1", "file-2"]);
    assert_eq!(transport.call_count(), 2);
}

#[tokio::test]
async fn a_lookup_of_no_name_is_refused_before_asking() {
    let (store, transport, _) = scripted_drive([]);

    let error = store.objects_named("").await.unwrap_err();

    assert!(matches!(error, Error::Unsupported { .. }), "got {error:?}");
    assert_eq!(transport.call_count(), 0);
}
