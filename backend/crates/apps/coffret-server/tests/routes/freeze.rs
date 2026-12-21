//! The freeze a book drop arms, the one a folder's "Pack this folder…" arms
//! after its preview, and the one a stopped run's button takes up again
//! (spec: PK-17).

use serde_json::json;

use crate::support::{freeze, json as body_of, rows_of, without_server, written, Served};

/// The three pages of the book the freeze cases bring in.
const BOOK: [(&str, &[u8]); 3] = [
    ("page-001.jpg", b"the first page"),
    ("page-002.jpg", b"the second page"),
    ("page-003.jpg", b"the third page"),
];

/// The whole of what a book drop is for. Three pages land in a folder somebody
/// made in the browser, the freeze the drop armed packs them, and what the
/// Library ends up holding is Packs rather than one Container per page
/// (spec: PK-1, PK-7, PK-17).
///
/// And the sync is not armed. That is not a detail: a sync over these files
/// would carry each of them in as a Container of its own, which is the shape the
/// freeze exists to avoid — so a drop that armed both would pack a book that had
/// already been committed one page at a time.
#[tokio::test]
async fn a_book_dropped_into_a_new_folder_is_packed_rather_than_synced() {
    let served = Served::library().await;

    let (status, answer) = body_of(served.upload_book("scans/vol-1", &BOOK).await).await;
    assert_eq!(status, 200);
    assert_eq!(
        written(&answer),
        [
            "scans/vol-1/page-001.jpg",
            "scans/vol-1/page-002.jpg",
            "scans/vol-1/page-003.jpg",
        ],
    );
    assert_eq!(answer["refused"], json!([]));

    served.freeze_idle().await;
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&work)["folder"], "scans/vol-1");
    assert_eq!(freeze(&work)["status"], "done");
    assert_eq!(freeze(&work)["packs"], 1);
    assert_eq!(freeze(&work)["entries"], 3);
    assert_eq!(freeze(&work)["findings"], json!([]));
    assert_eq!(freeze(&work)["stopped"], serde_json::Value::Null);
    assert_eq!(
        work["sync"],
        serde_json::Value::Null,
        "a book drop arms the freeze and nothing else: {work}",
    );

    assert_eq!(
        rows_of(&served, "scans/vol-1").await,
        BOOK.map(|(name, _)| (name.to_owned(), "present".to_owned(), "pack".to_owned())),
        "every page is an Entry this device has, and all of them live in Packs",
    );
    // And the folder is in the Library rather than only on this device: a folder
    // is what the separators of its Entries' paths imply (spec: EP-2), so the
    // tree draws it only once something under it is committed.
    let (_, listed) = body_of(served.get("/api/folders").await).await;
    assert_eq!(
        listed,
        json!({ "folders": ["albums", "albums/2026", "books", "scans", "scans/vol-1"] }),
    );
}

// EP-9: a folder no mapping of this device reaches has nowhere to put a single
// page, so the whole drop is refused at once — before any byte, and whichever
// gesture it was.
#[tokio::test]
async fn a_book_dropped_where_this_device_has_no_folder_is_refused_whole() {
    let served = Served::mapping_only("albums").await;

    let (status, refusal) = body_of(served.upload_book("books/vol-1", &BOOK).await).await;
    assert_eq!(status, 409);
    assert_eq!(refusal["error"], "refused_placement");
    assert_eq!(refusal["reason"], "unmapped");

    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(
        without_server(&work),
        json!({
            "library": "unlocked",
            "lock": null,
            "catalog": { "state": "caught_up", "stopped": null },
            "turn": null,
            "fill": null,
            "sync": null,
            "reconnect": null,
            "freeze": null,
            "delete": null,
            "moves": [],
            "log": [],
            "adds": [],
            "findings": [],
        }),
        "nothing landed, so there is nothing to pack",
    );
}

// PK-10, PK-12: the per-part rules are the drop's, not the sync's, so a book
// drop meets them identically. A page whose name the Library already holds
// inside a Pack is refused by name — coffret cannot replace one yet — and the
// page beside it lands and is packed.
#[tokio::test]
async fn a_page_the_library_holds_inside_a_pack_is_refused_and_the_rest_is_packed() {
    let served = Served::packed_library().await;

    let (status, answer) = body_of(
        served
            .upload_book(
                "books",
                &[("page-001.png", b"mine"), ("page-002.png", b"next")],
            )
            .await,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(written(&answer), ["books/page-002.png"]);
    assert_eq!(answer["refused"][0]["name"], "page-001.png");
    assert_eq!(answer["refused"][0]["reason"], "pack_resident");
    assert!(
        !served.holds("books/page-001.png"),
        "the refusal was decided before any byte was written",
    );

    served.freeze_idle().await;
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&work)["status"], "done");
    assert_eq!(freeze(&work)["entries"], 1);
    assert_eq!(
        rows_of(&served, "books").await,
        [
            (
                "page-001.png".to_owned(),
                "remote".to_owned(),
                "pack".to_owned()
            ),
            (
                "page-002.png".to_owned(),
                "present".to_owned(),
                "pack".to_owned()
            ),
        ],
        "the page that landed was packed, and the Pack beside it was left alone",
    );
}

// One book at a time. A second folder asked for while one is being packed waits
// its turn rather than taking its place: a freeze commits one batch (spec:
// PK-7), so one abandoned half way brings in none of its book — where a
// fill, which does follow whoever is clicking, leaves behind exactly the files
// it had already brought over.
//
// Two armings with nothing awaited between them, which is the one way to say
// this as a case: anything awaited would let the worker finish the first.
#[tokio::test]
async fn a_second_book_waits_for_the_first_rather_than_taking_its_place() {
    let served = Served::library().await;
    served.plant_locally("scans/vol-1/page-001.jpg", b"the first book");
    served.plant_locally("scans/vol-2/page-001.jpg", b"the second book");

    served.arm_freeze("scans/vol-1");
    served.arm_freeze("scans/vol-2");
    served.freeze_idle().await;

    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&work)["folder"], "scans/vol-2");
    assert_eq!(freeze(&work)["status"], "done");
    assert_eq!(
        freeze(&work)["entries"],
        1,
        "the run on record is the second book's own, not one sweep of both",
    );

    for folder in ["scans/vol-1", "scans/vol-2"] {
        assert_eq!(
            rows_of(&served, folder).await,
            [(
                "page-001.jpg".to_owned(),
                "present".to_owned(),
                "pack".to_owned()
            )],
            "{folder} was packed, its run not superseded by the other's",
        );
    }
}

// A Storage that has gone stops a freeze the way it stops a fill and a sync, and
// it is reported the same way: the pages stay in the folder, the Library is
// untouched, and `POST /api/freeze` is the whole of the recovery — no restart
// and no dropping the book again.
#[tokio::test]
async fn storage_stops_a_freeze_and_the_book_can_be_packed_again() {
    let served = Served::library().await;
    served.halt_storage();

    let (status, answer) = body_of(served.upload_book("scans/vol-1", &BOOK).await).await;
    assert_eq!(status, 200);
    assert_eq!(written(&answer).len(), 3);
    served.freeze_idle().await;

    let (_, stopped) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&stopped)["folder"], "scans/vol-1");
    assert_eq!(freeze(&stopped)["status"], "stopped");
    assert_eq!(freeze(&stopped)["stopped"]["error"], "storage");
    assert_eq!(freeze(&stopped)["packs"], 0);
    assert!(
        rows_of(&served, "scans/vol-1")
            .await
            .iter()
            .all(|(_, state, container)| state == "added" && container.is_empty()),
        "the pages are in the folder and the Library holds none of them",
    );

    served.resume_storage();
    let (status, armed) = body_of(served.post("/api/freeze?path=scans/vol-1").await).await;
    assert_eq!(status, 202);
    assert_eq!(
        freeze(&armed)["status"],
        "freezing",
        "the failure it is retrying is off the screen the moment the retry is armed",
    );

    served.freeze_idle().await;
    let (_, finished) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&finished)["status"], "done");
    assert_eq!(freeze(&finished)["entries"], 3);
    assert_eq!(freeze(&finished)["stopped"], serde_json::Value::Null);
    assert_eq!(
        rows_of(&served, "scans/vol-1").await,
        BOOK.map(|(name, _)| (name.to_owned(), "present".to_owned(), "pack".to_owned())),
    );
}

// The same for the books, and the case that made it a daily path: a browser
// queues a second book whenever somebody drops two in a session, and a freeze
// Storage stopped leaves its pages in a folder the browser made and the Library
// has never heard of. If the next book took that run off the wire, the folder
// would be named nowhere — a page that came back would draw no row for it, offer
// no way to walk in, and make no second attempt at it.
#[tokio::test]
async fn a_freeze_storage_stopped_is_still_named_once_the_next_book_runs() {
    let served = Served::library().await;
    served.plant_locally("scans/vol-1/page-001.jpg", b"the first book");
    served.plant_locally("scans/vol-2/page-001.jpg", b"the second book");
    served.halt_storage();

    served.arm_freeze("scans/vol-1");
    served.arm_freeze("scans/vol-2");
    served.freeze_idle().await;

    let (_, work) = body_of(served.get("/api/work").await).await;
    let latest = freeze(&work);
    assert_eq!(latest["folder"], "scans/vol-2");
    assert_eq!(latest["status"], "stopped");

    let displaced = latest["displaced"].as_array().expect("an array");
    assert_eq!(displaced.len(), 1, "the book the record was taken from");
    assert_eq!(displaced[0]["folder"], "scans/vol-1");
    assert_eq!(displaced[0]["status"], "stopped");
    assert_eq!(displaced[0]["stopped"]["error"], "storage");
    assert_eq!(displaced[0]["run"], 1);
    for list in ["waiting", "discarded", "displaced"] {
        assert!(
            displaced[0].get(list).is_none(),
            "the queue is the flow's, so a displaced book carries no `{list}`",
        );
    }
    assert_eq!(
        latest["discarded"].as_array().map(Vec::len),
        Some(0),
        "and not among the books that were thrown away before anything started \
         on them, which is a different thing and says so",
    );

    // Packing it again is what ends its notice, and the pages are still there to
    // pack: the folder was never the Library's, and nothing was committed. The
    // second book, which stopped in its turn, keeps its own line — it is still a
    // folder of pages outside the Library, and the one on record now says
    // nothing about it.
    served.resume_storage();
    assert_eq!(
        served.post("/api/freeze?path=scans/vol-1").await.status(),
        202
    );
    served.freeze_idle().await;

    let (_, finished) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&finished)["folder"], "scans/vol-1");
    assert_eq!(freeze(&finished)["status"], "done");
    assert_eq!(
        freeze(&finished)["displaced"]
            .as_array()
            .expect("an array")
            .iter()
            .map(|run| run["folder"].clone())
            .collect::<Vec<_>>(),
        ["scans/vol-2"],
        "the book pressed is off the list, and the one it took the record from is on it",
    );
    assert_eq!(
        rows_of(&served, "scans/vol-1").await,
        [(
            "page-001.jpg".to_owned(),
            "present".to_owned(),
            "pack".to_owned()
        )],
    );
}

// EP-9: a freeze of a folder no mapping reaches would walk to select nothing and
// commit nothing, so it is refused rather than armed — a `202` for work that
// cannot happen is a browser told to follow a run that will never say anything.
#[tokio::test]
async fn a_freeze_of_a_folder_no_mapping_of_this_device_reaches_is_refused() {
    let served = Served::mapping_only("albums").await;

    let (status, refusal) = body_of(served.post("/api/freeze?path=books").await).await;
    assert_eq!(status, 409);
    assert_eq!(refusal["error"], "refused_placement");
    assert_eq!(refusal["reason"], "unmapped");

    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(work["freeze"], serde_json::Value::Null);
}

// EP-2: the folder a freeze is asked for is held to the same shape every other
// path on these routes is, and refused before anything is armed.
#[tokio::test]
async fn a_freeze_of_something_that_is_not_a_folder_is_refused() {
    let served = Served::library().await;

    let (status, refusal) = body_of(served.post("/api/freeze?path=albums/../etc").await).await;
    assert_eq!(status, 400);
    assert_eq!(refusal["error"], "bad_path");

    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(work["freeze"], serde_json::Value::Null);
}

// PK-17: a freeze is of one folder, and a prefix narrowed to nothing selects
// every eligible Entry the mappings reach. An absent `?path=` is the Library
// root everywhere else on these routes, so leaving it out here would be the
// command line's whole-Library run arrived at by omission — and this fixture
// maps the Library root, which is the device on which nothing else stands
// between the two.
#[tokio::test]
async fn a_freeze_that_names_no_folder_is_refused() {
    let served = Served::library().await;

    let (status, refusal) = body_of(served.post("/api/freeze").await).await;
    assert_eq!(status, 400);
    assert_eq!(refusal["error"], "bad_path");

    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(work["freeze"], serde_json::Value::Null);
}

// A folder dropped onto the Library root may be added as a Pack too: what the
// freeze packs is the selection the drop wrote, not the folder it was dropped
// onto, so the root cannot become the whole Library. The files the fixture's
// Library already holds there are not drawn in, and the run is named by the
// folder that holds what was dropped (spec: PK-17).
#[tokio::test]
async fn a_folder_dropped_onto_the_library_root_packs_only_what_was_dropped() {
    let served = Served::library().await;
    served.plant_locally("stray.png", b"a file nobody dropped");

    let pages = BOOK.map(|(name, content)| (format!("vol-9/{name}"), content));
    let parts: Vec<(&str, &[u8])> = pages
        .iter()
        .map(|(name, content)| (name.as_str(), *content))
        .collect();
    let (status, answer) = body_of(served.upload_book("", &parts).await).await;
    assert_eq!(status, 200);
    assert_eq!(written(&answer).len(), BOOK.len());

    served.freeze_idle().await;
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&work)["folder"], "vol-9");
    assert_eq!(freeze(&work)["status"], "done");
    assert_eq!(freeze(&work)["entries"], BOOK.len());
    assert_eq!(
        rows_of(&served, "vol-9").await,
        BOOK.map(|(name, _)| (name.to_owned(), "present".to_owned(), "pack".to_owned())),
    );
    assert!(
        rows_of(&served, "")
            .await
            .iter()
            .all(|(name, _, container)| name != "stray.png" || container.is_empty()),
        "a file beside the drop that it did not carry is not packed",
    );
}

// PK-17, PK-1: a folder dropped into a same-name folder the Library already has
// packs the files the drop carried and nothing else. The one-file Entries that
// folder held before the drop are eligible for a freeze of the folder — and they
// stay in their one-file Containers, because the freeze's selection is what the
// drop wrote rather than what the folder holds.
#[tokio::test]
async fn a_folder_dropped_into_an_existing_one_packs_only_the_dropped_files() {
    let served = Served::library().await;
    let (status, _) = body_of(
        served
            .upload(
                "scans/vol-1",
                &[("old-1.jpg", b"an earlier page"), ("old-2.jpg", b"another")],
            )
            .await,
    )
    .await;
    assert_eq!(status, 200);
    served.sync_idle().await;
    let earlier = [
        (
            "old-1.jpg".to_owned(),
            "present".to_owned(),
            "one-file".to_owned(),
        ),
        (
            "old-2.jpg".to_owned(),
            "present".to_owned(),
            "one-file".to_owned(),
        ),
    ];
    assert_eq!(rows_of(&served, "scans/vol-1").await, earlier);

    let pages = BOOK.map(|(name, content)| (format!("vol-1/{name}"), content));
    let parts: Vec<(&str, &[u8])> = pages
        .iter()
        .map(|(name, content)| (name.as_str(), *content))
        .collect();
    let (status, answer) = body_of(served.upload_book("scans", &parts).await).await;
    assert_eq!(status, 200);
    assert_eq!(written(&answer).len(), BOOK.len());

    served.freeze_idle().await;
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&work)["folder"], "scans/vol-1");
    assert_eq!(freeze(&work)["status"], "done");
    assert_eq!(
        freeze(&work)["entries"],
        BOOK.len(),
        "the run packed the dropped pages and nothing beside them",
    );

    let mut expected: Vec<(String, String, String)> = BOOK
        .map(|(name, _)| (name.to_owned(), "present".to_owned(), "pack".to_owned()))
        .to_vec();
    expected.extend(earlier);
    expected.sort();
    let mut rows = rows_of(&served, "scans/vol-1").await;
    rows.sort();
    assert_eq!(
        rows, expected,
        "the earlier Entries stay in their one-file Containers",
    );
}

// The retry packs again what the stopped run was asked to pack. Asked for by
// folder, as the browser asks — and the one-file Entry that folder held before
// the drop is not drawn in by it (spec: PK-17).
#[tokio::test]
async fn packing_a_stopped_drop_again_packs_only_what_it_carried() {
    let served = Served::library().await;
    served
        .upload("scans", &[("old.jpg", b"an earlier page")])
        .await;
    served.sync_idle().await;
    served.halt_storage();

    let (status, _) = body_of(served.upload_book("scans", &BOOK).await).await;
    assert_eq!(status, 200);
    served.freeze_idle().await;
    let (_, stopped) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&stopped)["folder"], "scans");
    assert_eq!(freeze(&stopped)["status"], "stopped");

    served.resume_storage();
    assert_eq!(served.post("/api/freeze?path=scans").await.status(), 202);
    served.freeze_idle().await;

    let (_, finished) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&finished)["status"], "done");
    assert_eq!(freeze(&finished)["entries"], BOOK.len());
    assert!(
        rows_of(&served, "scans").await.contains(&(
            "old.jpg".to_owned(),
            "present".to_owned(),
            "one-file".to_owned()
        )),
        "the Entry the folder held before the drop is still in its own Container",
    );
}

// LA-49, PK-1, PK-2, EP-10, PK-17: the preview counts exactly what the freeze
// of the same folder then packs, at every depth — and leaves out, in its three
// groups, what the freeze leaves out. The folder holds every shape a scan tells
// apart: one-file Entries (one of them changed here, which is still packed:
// PK-13), a Pack whose pages this device has (one of them changed here), an
// Entry this device does not have, a file on disk this device never placed,
// and a file the Library has never seen, one folder down.
#[tokio::test]
async fn the_preview_counts_exactly_what_the_freeze_of_the_folder_packs() {
    let served = Served::library().await;

    let (status, _) = body_of(
        served
            .upload(
                "scans",
                &[("a.jpg", b"one page"), ("b.jpg", b"another page")],
            )
            .await,
    )
    .await;
    assert_eq!(status, 200);
    served.sync_idle().await;
    let (status, _) = body_of(served.upload_book("scans/packed", &BOOK).await).await;
    assert_eq!(status, 200);
    served.freeze_idle().await;

    served
        .commit_elsewhere("scans/remote.jpg", b"never here")
        .await;
    served
        .commit_elsewhere("scans/stray.jpg", b"placed by the other device")
        .await;
    assert_eq!(served.post("/api/refresh").await.status(), 200);

    served.plant_locally("scans/a.jpg", b"one page, edited here");
    served.plant_locally("scans/packed/page-002.jpg", b"the second page, edited here");
    served.plant_locally("scans/stray.jpg", b"a file with the same name");
    served.plant_locally("scans/deep/new.jpg", b"a new page");
    // What an operating system keeps is left as it is, and counted apart
    // (spec: EP-17).
    served.plant_locally("scans/.DS_Store", b"finder");
    served.plant_locally("scans/__MACOSX/._a.jpg", b"apple double");

    let (status, preview) = body_of(served.get("/api/freeze?path=scans").await).await;
    assert_eq!(status, 200, "{preview}");
    let selected: [&[u8]; 3] = [b"one page, edited here", b"another page", b"a new page"];
    assert_eq!(
        preview,
        json!({
            "folder": "scans",
            "files": 3,
            "bytes": selected.iter().map(|content| content.len()).sum::<usize>(),
            "in_pack": 2,
            "changed_in_pack": 1,
            "not_here": 2,
            "receiving": 0,
            "system_files": 1,
            "system_folders": 1,
            "unavailable": 0,
            "file_and_folder": 0,
            "in_the_way": [],
            "after_current": false,
            "already_packing": false,
        }),
    );

    let (status, armed) = body_of(served.post("/api/freeze?path=scans").await).await;
    assert_eq!(status, 202, "{armed}");
    served.freeze_idle().await;
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&work)["folder"], "scans");
    assert_eq!(freeze(&work)["status"], "done");
    assert_eq!(
        freeze(&work)["entries"],
        preview["files"],
        "the freeze packed exactly the files the preview counted: {work}",
    );

    let containers = |rows: Vec<(String, String, String)>| {
        rows.into_iter()
            .map(|(name, state, container)| format!("{name} {state} {container}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        containers(rows_of(&served, "scans").await),
        [
            "a.jpg present pack",
            "b.jpg present pack",
            "remote.jpg remote one-file",
            "stray.jpg remote one-file",
        ],
        "the one-file Entries this device has were absorbed, and the two it does \
         not have were left alone",
    );
    assert_eq!(
        containers(rows_of(&served, "scans/deep").await),
        ["new.jpg present pack"],
    );
}

// LA-49, EP-6: where a file the freeze would pack would make a path both a
// file and a folder, the preview says so, naming the file and what to rename,
// and the freeze then asked for anyway packs nothing and says the same in the
// Activity panel. `scans/notes` is an Entry another device committed, and a
// file this device has under a folder of that name would make it both.
#[tokio::test]
async fn the_preview_names_what_would_refuse_the_freeze_and_the_run_refuses_it() {
    let served = Served::library().await;
    served
        .commit_elsewhere("scans/notes", b"a file named as a folder")
        .await;
    assert_eq!(served.post("/api/refresh").await.status(), 200);
    served.plant_locally("scans/a.jpg", b"a page that could be packed");
    served.plant_locally("scans/notes/x.jpg", b"a page under the name");

    let (status, preview) = body_of(served.get("/api/freeze?path=scans").await).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["file_and_folder"], 1, "{preview}");
    assert_eq!(
        preview["in_the_way"],
        json!([{
            "path": "scans/notes/x.jpg",
            "message": "adding this file would make \"scans/notes\" both a file and a folder; \
                        rename the file or the folder, then pack again",
        }]),
    );

    let (status, armed) = body_of(served.post("/api/freeze?path=scans").await).await;
    assert_eq!(status, 202, "{armed}");
    served.freeze_idle().await;
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&work)["status"], "done", "{work}");
    assert_eq!(freeze(&work)["packs"], 0, "nothing was packed: {work}");
    assert_eq!(freeze(&work)["entries"], 0);
    assert_eq!(
        freeze(&work)["findings"],
        json!([{
            "path": "scans/notes/x.jpg",
            "message": "nothing was packed, because adding this file would make \"scans/notes\" \
                        both a file and a folder; rename the file or the folder, then pack \
                        again",
            "reason": "surfaced",
            "surfaced": "FileAndFolder",
        }]),
    );
}

// EP-6, PK-17, LA-12: a drop's freeze refused because one of its files would
// make a path both a file and a folder is packed again from its line once the
// file is renamed: the drop's pages, and the renamed file beside them — which
// no drop wrote, but whose line said to rename it and pack again — and not the
// one-file Entry the folder held before the drop.
#[tokio::test]
async fn packing_a_refused_drop_again_takes_the_renamed_file_and_leaves_the_entries() {
    let served = Served::library().await;
    served
        .upload("scans", &[("old.jpg", b"an earlier page")])
        .await;
    served.sync_idle().await;
    served
        .commit_elsewhere("scans/notes/x.jpg", b"a page under the name")
        .await;

    let mut parts: Vec<(&str, &[u8])> = BOOK.to_vec();
    parts.push(("notes", b"what the reader noted down"));
    let (status, _) = body_of(served.upload_book("scans", &parts).await).await;
    assert_eq!(status, 200);
    served.freeze_idle().await;
    let (_, refused) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&refused)["folder"], "scans");
    assert_eq!(freeze(&refused)["packs"], 0, "{refused}");
    assert_eq!(
        freeze(&refused)["findings"][0]["surfaced"],
        "FileAndFolder",
        "{refused}",
    );

    std::fs::rename(
        served.local_path("scans/notes"),
        served.local_path("scans/notes.txt"),
    )
    .expect("the file is renamed on the disk");
    assert_eq!(served.post("/api/freeze?path=scans").await.status(), 202);
    served.freeze_idle().await;

    let (_, packed) = body_of(served.get("/api/work").await).await;
    assert_eq!(freeze(&packed)["status"], "done");
    assert_eq!(
        freeze(&packed)["entries"],
        BOOK.len() + 1,
        "the pages and the renamed file: {packed}",
    );
    let rows = rows_of(&served, "scans").await;
    for name in BOOK.map(|(name, _)| name).into_iter().chain(["notes.txt"]) {
        assert!(
            rows.contains(&(name.to_owned(), "present".to_owned(), "pack".to_owned())),
            "{name} is packed: {rows:?}",
        );
    }
    assert!(
        rows.contains(&(
            "old.jpg".to_owned(),
            "present".to_owned(),
            "one-file".to_owned()
        )),
        "the Entry the folder held before the drop is still in its own Container",
    );
}

// LA-49: the preview changes nothing: it reaches no Storage — so it answers with
// Storage gone — writes nothing on this device, and arms nothing.
#[tokio::test]
async fn the_preview_changes_nothing() {
    let served = Served::library().await;
    served.plant_locally("scans/vol-1/page-001.jpg", b"a page");
    let listed = rows_of(&served, "scans/vol-1").await;
    let on_disk = served.folder_names("scans/vol-1");
    served.halt_storage();

    let (status, preview) = body_of(served.get("/api/freeze?path=scans/vol-1").await).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["files"], 1);
    assert_eq!(
        served.refused_reads(),
        0,
        "no read of Storage was even tried"
    );

    assert_eq!(rows_of(&served, "scans/vol-1").await, listed);
    assert_eq!(served.folder_names("scans/vol-1"), on_disk);
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(work["freeze"], serde_json::Value::Null, "nothing was armed");
    assert_eq!(work["sync"], serde_json::Value::Null);
}

// LA-49: a folder with nothing to pack is answered with zero and the reasons,
// rather than refused: it is a folder a freeze could be asked for, and what it
// would do is nothing.
#[tokio::test]
async fn a_folder_already_in_packs_previews_nothing_to_pack_and_says_why() {
    let served = Served::library().await;
    let (status, _) = body_of(served.upload_book("scans/vol-1", &BOOK).await).await;
    assert_eq!(status, 200);
    served.freeze_idle().await;

    let (status, preview) = body_of(served.get("/api/freeze?path=scans/vol-1").await).await;
    assert_eq!(status, 200);
    assert_eq!(preview["files"], 0);
    assert_eq!(preview["bytes"], 0);
    assert_eq!(preview["in_pack"], BOOK.len());

    let (status, remote) = body_of(served.get("/api/freeze?path=albums").await).await;
    assert_eq!(status, 200);
    assert_eq!(remote["files"], 0);
    assert_eq!(
        remote["not_here"], 5,
        "every Entry under albums is one this device has not fetched: {remote}",
    );
}

// LA-49: while a freeze is running, the preview says the one asked for would
// wait its turn — what the `POST` does with it.
#[tokio::test]
async fn the_preview_says_a_freeze_would_wait_for_the_one_running() {
    let served = Served::library().await;
    served.plant_locally("scans/vol-1/page-001.jpg", b"the first book");
    served.plant_locally("scans/vol-2/page-001.jpg", b"the second book");
    served.hold_storage();

    served.arm_freeze("scans/vol-1");
    // No sleep and no guess: the read is counted as it arrives, so the first
    // freeze is inside Storage when the preview is asked.
    while served.held_reads() == 0 {
        tokio::task::yield_now().await;
    }
    let (status, preview) = body_of(served.get("/api/freeze?path=scans/vol-2").await).await;
    served.release_storage();
    served.freeze_idle().await;

    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["files"], 1);
    assert_eq!(preview["after_current"], true);
    assert_eq!(preview["already_packing"], false);
}

// LA-49: and the folder being packed, or already waiting its turn, is said to
// be so rather than promised a run after the current one: the `POST` arms
// nothing more for it.
#[tokio::test]
async fn the_preview_says_a_folder_running_or_waiting_is_being_packed_already() {
    let served = Served::library().await;
    served.plant_locally("scans/vol-1/page-001.jpg", b"the first book");
    served.plant_locally("scans/vol-2/page-001.jpg", b"the second book");
    served.hold_storage();

    served.arm_freeze("scans/vol-1");
    while served.held_reads() == 0 {
        tokio::task::yield_now().await;
    }
    let (_, running) = body_of(served.get("/api/freeze?path=scans/vol-1").await).await;
    let (status, armed) = body_of(served.post("/api/freeze?path=scans/vol-2").await).await;
    let (_, waiting) = body_of(served.get("/api/freeze?path=scans/vol-2").await).await;
    let (_, again) = body_of(served.post("/api/freeze?path=scans/vol-2").await).await;
    served.release_storage();
    served.freeze_idle().await;

    assert_eq!(running["already_packing"], true, "{running}");
    assert_eq!(status, 202, "{armed}");
    assert_eq!(waiting["already_packing"], true, "{waiting}");
    assert_eq!(freeze(&armed)["waiting"], json!(["scans/vol-2"]));
    assert_eq!(
        freeze(&again)["waiting"],
        freeze(&armed)["waiting"],
        "and pressing Pack on it anyway queues nothing more",
    );
    let (_, idle) = body_of(served.get("/api/freeze?path=scans/vol-2").await).await;
    assert_eq!(
        idle["already_packing"], false,
        "once the runs are over the folder is no longer being packed: {idle}",
    );
}

// LA-49: the preview is refused where the freeze is (spec: EP-9, PK-17),
// because a count of what a refused call would pack is a count of nothing.
#[tokio::test]
async fn the_preview_is_refused_where_the_freeze_is() {
    let unmapped = Served::mapping_only("albums").await;
    let (status, refusal) = body_of(unmapped.get("/api/freeze?path=books").await).await;
    assert_eq!(status, 409);
    assert_eq!(refusal["reason"], "unmapped");

    let served = Served::library().await;
    let (status, refusal) = body_of(served.get("/api/freeze").await).await;
    assert_eq!(status, 400);
    assert_eq!(refusal["error"], "bad_path");
    let (status, refusal) = body_of(served.get("/api/freeze?path=").await).await;
    assert_eq!(status, 400);
    assert_eq!(refusal["error"], "bad_path");
}
