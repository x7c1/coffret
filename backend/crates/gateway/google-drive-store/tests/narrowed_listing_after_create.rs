//! Whether a listing narrowed by how names start shows an object as soon as it
//! has been created.
//!
//! Drive has no listing by prefix. What stands in for one is `files.list` with
//! `name contains '<prefix>'` (see `name_prefixes_query`), which the check a
//! join makes before it reads anything already relies on — but only to find
//! *one* head or Snapshot in a folder that has held them for a while. Reading
//! a Library's control objects through the same query asks for more: every
//! control object, the one created a moment ago included. A head the listing
//! leaves out is a commit a device does not see.
//!
//! The published documentation says a prefix of the name matches and does not
//! say whether the narrowed listing is as current as the unnarrowed one, so
//! this case asks Drive. It creates control objects and Containers in turn,
//! and after each create it reads the narrowed listing — every page of it, at
//! a page size small enough to need several — and holds it to exactly the
//! control objects created so far. Then it trashes one and holds the listing
//! to the rest.
//!
//! Observed 2026-11-29 against a real account: the narrowed listing is current.
//! Each of eighteen control objects was in it on the first read after its
//! create, the trashed one was out of it on the first read after its trash, and
//! no Container's name came back. The case pins that answer: a narrowed listing
//! that lags would make it unfit to read a Library's control objects through.
//!
//! Observed again 2026-11-30, with the pieces of an Index Snapshot among the
//! prefixes — a catch-up and a checkpoint list them under their own prefix,
//! and a piece the listing leaves out is a checkpoint a device steps over.
//! Each of twenty control objects, five of each role, was in the listing on
//! the first read after its create, the trashed one was out of it on the
//! first read after its trash, and no Container's name came back.
//!
//! A name the query returns that no prefix starts is reported and not failed:
//! the query narrows a listing without deciding it, and a caller reads each
//! name for what it is. A control object the query leaves out is the failure.
//! When one is left out the case keeps asking, so that what it reports is how
//! long Drive took rather than only that it was late.
//!
//! It takes the same environment as the conformance target (see its module
//! doc) and is skipped without it.

mod support;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use coffret_model::ControlObjectName;
use coffret_usecase::{ByteStream, ObjectStore};
use google_drive_store::http::{HttpRequest, Method};
use google_drive_store::{authorization, name_prefixes_query, DriveApi};

/// What every control object's name starts with: a head, an Index Snapshot,
/// a Keyring replica, a piece of an Index Snapshot.
///
/// Taken from the names the model spells, so a role added there is a role
/// this case asks about.
const PREFIXES: [&str; 4] = [
    ControlObjectName::NAME_PREFIXES[0],
    ControlObjectName::NAME_PREFIXES[1],
    ControlObjectName::NAME_PREFIXES[2],
    ControlObjectName::INDEX_SNAPSHOT_PIECE_NAME_PREFIX,
];

/// How many control objects, and as many Containers, the case creates: five of
/// each role.
const ROUNDS: u64 = 20;

/// Small, so the narrowed listing runs to several pages.
const PAGE_SIZE: &str = "4";

/// How long a control object may stay out of the listing before the case
/// stops asking.
const PATIENCE: Duration = Duration::from_secs(60);

/// The most one page of the listing may weigh.
const PAGE_CEILING: u64 = 1024 * 1024;

#[tokio::test]
async fn a_narrowed_listing_shows_a_control_object_as_soon_as_it_is_created() {
    let Some(drive) = support::drive(|settings| settings).await else {
        eprintln!("skipped: {} is not set", support::FOLDER_ID);
        return;
    };
    let (api, folder_id) = drive.api();
    let query = name_prefixes_query(folder_id, &PREFIXES);

    let mut expected = BTreeSet::new();
    let mut strays = BTreeSet::new();
    let mut slowest = Duration::ZERO;
    let mut late = Vec::new();
    let mut last = None;

    for round in 1..=ROUNDS {
        drive
            .put(&container_name(round), body())
            .await
            .expect("a Container must be storable");
        let name = control_name(round);
        let stored = drive
            .put(&name, body())
            .await
            .expect("a control object must be storable");
        expected.insert(name.clone());
        last = Some((name.clone(), stored.object_ref));

        let waited = wait_for(&api, &query, &expected, &mut strays).await;
        if waited > Duration::ZERO {
            late.push(format!("{name} after {waited:?}"));
        }
        slowest = slowest.max(waited);
    }

    let (name, object) = last.expect("at least one round ran");
    drive
        .trash(&object)
        .await
        .expect("a control object must be trashable");
    expected.remove(&name);
    let waited = wait_for(&api, &query, &expected, &mut strays).await;
    if waited > Duration::ZERO {
        late.push(format!("{name} still listed {waited:?} after its trash"));
    }
    slowest = slowest.max(waited);

    if strays.is_empty() {
        eprintln!("DRIVE FINDING: the narrowed listing returned no name outside the prefixes");
    } else {
        eprintln!("DRIVE FINDING: the narrowed listing also returned {strays:?}");
    }
    eprintln!("DRIVE FINDING: the slowest narrowed listing to catch up took {slowest:?}");

    assert!(
        late.is_empty(),
        "the narrowed listing was not current right after a change: {late:?}"
    );
}

/// Reads the narrowed listing until it holds exactly `expected` among the
/// names the prefixes start, and returns how long that took beyond the first
/// read — zero when the first read already agreed.
async fn wait_for(
    api: &DriveApi,
    query: &str,
    expected: &BTreeSet<String>,
    strays: &mut BTreeSet<String>,
) -> Duration {
    let started = Instant::now();
    let mut first = true;
    loop {
        let (listed, others) = narrowed_listing(api, query).await;
        strays.extend(others);
        if &listed == expected {
            return if first {
                Duration::ZERO
            } else {
                started.elapsed()
            };
        }
        first = false;
        assert!(
            started.elapsed() < PATIENCE,
            "the narrowed listing still disagrees after {PATIENCE:?}: \
             missing {:?}, unexpected {:?}",
            expected.difference(&listed).collect::<Vec<_>>(),
            listed.difference(expected).collect::<Vec<_>>(),
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Every page of the narrowed listing: the names a prefix starts, and the
/// names none does.
async fn narrowed_listing(api: &DriveApi, query: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut listed = BTreeSet::new();
    let mut others = BTreeSet::new();
    let mut page: Option<String> = None;
    loop {
        let url = {
            let mut pairs = url::form_urlencoded::Serializer::new(String::new());
            pairs.extend_pairs([
                ("q", query),
                ("fields", "nextPageToken,files(name)"),
                ("pageSize", PAGE_SIZE),
            ]);
            if let Some(token) = &page {
                pairs.append_pair("pageToken", token);
            }
            format!("{}?{}", api.endpoints().files(), pairs.finish())
        };
        let response = api
            .send(|token| {
                let (header, value) = authorization(token);
                HttpRequest::new(Method::Get, &url)
                    .with_header(header, value)
                    .within(PAGE_CEILING)
            })
            .await
            .expect("the narrowed listing must be answered");
        assert!(
            response.is_success(),
            "Drive refused the narrowed listing with {}",
            response.status()
        );
        let bytes = response
            .into_body()
            .into_bytes_within(PAGE_CEILING)
            .await
            .expect("a page of the listing must arrive whole");
        let answer: serde_json::Value =
            serde_json::from_slice(&bytes).expect("a page of the listing must be JSON");

        for file in answer["files"].as_array().into_iter().flatten() {
            let name = file["name"]
                .as_str()
                .expect("every listed file must carry its name")
                .to_owned();
            if PREFIXES.iter().any(|prefix| name.starts_with(prefix)) {
                listed.insert(name);
            } else {
                others.insert(name);
            }
        }
        match answer["nextPageToken"].as_str() {
            Some(token) => page = Some(token.to_owned()),
            None => return (listed, others),
        }
    }
}

/// A name shaped like the control object round `round` would write: the four
/// roles in turn.
fn control_name(round: u64) -> String {
    match round % 4 {
        0 => format!("head-{round}.cfrt"),
        1 => format!("idx-{round}.cfrt"),
        2 => format!("key-{round}-{:064x}-r0-of-3.cfrt", round),
        _ => format!("piece-{round}-{:064x}.cfrt", round),
    }
}

/// A name shaped like a Container's: 32 hexadecimal digits, spread so that the
/// names share no beginning.
fn container_name(round: u64) -> String {
    format!(
        "{:032x}.cfrt",
        u128::from(round).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835)
    )
}

/// What every object in the case holds; the listing never reads it.
fn body() -> ByteStream {
    ByteStream::from(b"an object the listing is asked about".to_vec())
}
