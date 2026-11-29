//! What a server's Entry fetches do not ask Storage again.
//!
//! A command line fetches once and catches up, lists, and reads the Container's
//! front for that one Entry. A server fetches hundreds of Entries over one
//! catalog, and none of those answers changes between two of them — so it
//! keeps the listing its last catch-up walked and each Container's front, and
//! reads each again only where it is no longer true (spec: FM-2, PK-20). The
//! committed Keyring is read by a catch-up that moves the catalog, which keeps
//! its envelopes on the device, and a fetch opens its Container with the one
//! kept and reads no replica (spec: KL-1, KL-19).
//!
//! Every case here counts what reached Storage, in order: a listing page, a
//! whole object (a Keyring replica), a Container's header, its meta section,
//! and a parcel.

use coffret_logging::testing::CapturedLogs;
use serde_json::json;
use tracing::Level;

use crate::support::{bytes, fill, json as body_of, sync, Asked, Served};

/// How many of the calls were whole-object reads: a Keyring replica, or a
/// control object a catch-up reads.
fn whole_reads(asked: &[Asked]) -> usize {
    asked.iter().filter(|asked| **asked == Asked::Whole).count()
}

/// How many were listing pages.
fn listings(asked: &[Asked]) -> usize {
    asked
        .iter()
        .filter(|asked| **asked == Asked::Listed)
        .count()
}

/// How many catch-ups an Entry fetch made, out of the line each one writes.
fn catch_ups_for_a_fetch(logs: &CapturedLogs) -> usize {
    logs.at(Level::INFO)
        .into_iter()
        .filter(|event| {
            event.message() == "the catalog was caught up with the Library"
                && event.field("operation") == "fetch"
        })
        .count()
}

/// Which refusal each of those catch-ups was made for, out of the line the
/// fetch writes before it: `not_found` where Storage said it holds no such
/// object, `unreachable` where no handle reached it.
fn stale_refusals(logs: &CapturedLogs) -> Vec<String> {
    logs.at(Level::INFO)
        .into_iter()
        .filter(|event| {
            event
                .message()
                .starts_with("the Container the catalog names is out of")
        })
        .map(|event| event.field("refusal"))
        .collect()
}

/// Opens one file and waits for the fill it arms, so that what a case counts
/// next is its own.
async fn open(served: &Served, path: &str, content: &[u8]) {
    let answer = served.get(&format!("/api/file?path={path}")).await;
    assert_eq!(answer.status(), 200, "{path} opens");
    assert_eq!(bytes(answer).await, content);
    served.fill_idle().await;
}

/// A server whose catalog knows two Containers this device never read, each
/// alone in its folder so the fill a fetch arms has nothing to bring over.
async fn two_containers() -> Served {
    let served = Served::library().await;
    served.commit_elsewhere("solo/one.png", b"one").await;
    served.commit_elsewhere("solo2/two.png", b"two").await;
    served.start_up().await;
    served.forget_reads();
    served
}

// A reader on its second page of an unfetched book: the Container's front was
// read for the first, the catalog was caught up as the server started and its
// envelopes kept, and none of that has changed since. So the one thing asked of
// Storage is the parcel the page lies in.
#[tokio::test]
async fn a_second_entry_of_one_container_costs_its_parcel_and_nothing_else() {
    let served = Served::library().await;
    // One Pack, three folders: the first page in parcel 0, the last in parcel 1,
    // and between them one that runs across the boundary. Each alone in its
    // folder, so opening one arms a fill with nothing to bring over.
    for (index, (path, len)) in [
        ("scans/a/000.jpg", 512 * 1024),
        ("scans/b/001.jpg", 1024 * 1024),
        ("scans/c/002.jpg", 256 * 1024),
    ]
    .into_iter()
    .enumerate()
    {
        served
            .commit_elsewhere(path, &vec![0x40 + index as u8; len])
            .await;
    }
    served.pack_elsewhere("scans").await;
    served.start_up().await;
    served.forget_reads();

    open(&served, "scans/a/000.jpg", &vec![0x40; 512 * 1024]).await;
    served.forget_reads();

    open(&served, "scans/c/002.jpg", &vec![0x42; 256 * 1024]).await;
    let asked = served.asked();
    assert_eq!(asked.len(), 1, "one read and no more: {asked:?}");
    assert!(asked[0].is_parcel(), "and it is the parcel: {asked:?}");
}

// A second Container in the same process: its front is new, so it is read —
// header, then meta section — and then its parcel. The listing is the one the
// startup catch-up walked, and neither fetch reads the Keyring: both open their
// Containers with the envelopes that catch-up kept (spec: KL-19).
#[tokio::test]
async fn an_entry_of_another_container_reads_its_front_and_parcel_and_no_listing_or_keyring() {
    let served = two_containers().await;

    open(&served, "solo/one.png", b"one").await;
    let first = served.asked();
    assert_eq!(
        listings(&first),
        0,
        "the listing the startup catch-up walked is the one used: {first:?}",
    );
    assert_eq!(whole_reads(&first), 0, "no Keyring read: {first:?}");
    assert_eq!(served.keyring_reads(), 0, "{first:?}");
    served.forget_reads();

    open(&served, "solo2/two.png", b"two").await;
    let second = served.asked();
    assert_eq!(second.len(), 3, "{second:?}");
    assert!(second[0].is_header(), "{second:?}");
    assert!(second[1].is_meta(), "{second:?}");
    assert!(second[2].is_parcel(), "{second:?}");
}

// Another device commits, which names a new Keyring in the head it writes
// (spec: KL-1). A refresh brings this catalog there, and it is the refresh that
// reads the Keyring that head names, keeping its envelopes on the device
// (spec: KL-19): the Container the next fetch opens is keyed only there, and
// the fetch opens it with the envelope kept, reading no replica.
#[tokio::test]
async fn a_catch_up_to_a_new_keyring_reads_it_and_the_next_fetch_does_not() {
    let served = two_containers().await;
    open(&served, "solo/one.png", b"one").await;

    served.commit_elsewhere("solo3/three.png", b"three").await;
    served.forget_reads();
    let (status, refreshed) = body_of(served.post("/api/refresh").await).await;
    assert_eq!(status, 200);
    assert_eq!(refreshed["advanced"], true);
    assert_eq!(
        served.keyring_reads(),
        1,
        "the refresh reads the newly committed Keyring: {:?}",
        served.asked()
    );
    served.forget_reads();

    open(&served, "solo3/three.png", b"three").await;
    let asked = served.asked();
    assert_eq!(
        listings(&asked),
        0,
        "the refresh's listing is kept: {asked:?}"
    );
    assert_eq!(served.keyring_reads(), 0, "the envelope kept: {asked:?}");
    assert_eq!(whole_reads(&asked), 0, "{asked:?}");

    // And kept for every Container: the next one is opened the same way.
    served.forget_reads();
    open(&served, "solo2/two.png", b"two").await;
    assert_eq!(whole_reads(&served.asked()), 0);
}

// A lock takes the keys and everything the process kept beside them
// (spec: DK-2, DK-4). The envelopes the device keeps are no key: each is sealed
// under a key derived from the Master Key, which the lock took (spec: FM-14,
// KL-19), and they stay in the Index. So the first fetch after the unlock opens
// its Container with the one kept and reads no replica.
#[tokio::test]
async fn a_fetch_after_a_lock_opens_its_container_with_the_envelope_kept() {
    let served = two_containers().await;
    open(&served, "solo/one.png", b"one").await;

    served.lock();
    served.unlock();
    served.forget_reads();

    open(&served, "solo2/two.png", b"two").await;
    let asked = served.asked();
    assert_eq!(whole_reads(&asked), 0, "no Keyring read: {asked:?}");
    assert_eq!(served.keyring_reads(), 0, "{asked:?}");
}

// A fill walking a book: the first Entry's fetch reads the Container's front,
// opening it with the envelope the device keeps (spec: KL-19), and every one
// after it reads parcels and nothing else.
#[tokio::test]
async fn a_fill_moving_through_one_container_reads_only_parcels_after_the_first() {
    let served = Served::library().await;
    let pages: [(&str, usize); 4] = [
        ("scans/vol/000.jpg", 300 * 1024),
        ("scans/vol/001.jpg", 1536 * 1024),
        ("scans/vol/002.jpg", 400 * 1024),
        ("scans/vol/003.jpg", 400 * 1024),
    ];
    for (index, (path, len)) in pages.iter().enumerate() {
        served
            .commit_elsewhere(path, &vec![0x40 + index as u8; *len])
            .await;
    }
    served.pack_elsewhere("scans").await;
    served.start_up().await;
    served.forget_reads();

    served.arm_fill("scans/vol");
    served.fill_idle().await;
    for (path, _) in pages {
        assert!(served.holds(path), "{path} was brought over");
    }

    let asked = served.asked();
    assert_eq!(listings(&asked), 0, "{asked:?}");
    assert_eq!(whole_reads(&asked), 0, "no Keyring read: {asked:?}");
    assert_eq!(served.keyring_reads(), 0, "{asked:?}");
    assert_eq!(
        asked.iter().filter(|asked| asked.is_header()).count(),
        1,
        "{asked:?}"
    );
    assert_eq!(
        asked.iter().filter(|asked| asked.is_meta()).count(),
        1,
        "{asked:?}"
    );
    let first_parcel = asked
        .iter()
        .position(Asked::is_parcel)
        .expect("a parcel was read");
    assert!(
        asked[first_parcel..].iter().all(Asked::is_parcel),
        "after the first parcel, nothing but parcels: {asked:?}",
    );
}

// Another device packed a folder and the Containers its files lived in are
// gone from Storage. This catalog has not replayed that, so it names a
// Container that is not there; the fetch catches the catalog up once, through
// the run a refresh takes, and places the Entry out of the Pack holding it now.
#[tokio::test]
async fn a_container_gone_from_storage_is_caught_up_with_once_and_read_where_it_is_now() {
    let served = Served::library().await;
    served.pack_elsewhere("albums/2026").await;
    served
        .purge_served_container_of("albums/2026/spring.jpg")
        .await;
    let logs = CapturedLogs::capture();

    let answer = served.get("/api/file?path=albums/2026/spring.jpg").await;
    assert_eq!(answer.status(), 200);
    assert_eq!(bytes(answer).await, b"spring");
    served.fill_idle().await;

    assert_eq!(catch_ups_for_a_fetch(&logs), 1, "{}", logs.text());
    assert_eq!(stale_refusals(&logs), ["not_found"], "{}", logs.text());
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(
        work["catalog"],
        json!({ "state": "caught_up", "stopped": null }),
        "the catch-up is the catalog's own, and says so: {work}",
    );
}

// The same, where the other device deleted the Entry: once caught up, the
// catalog holds nothing at that path, and that is the answer.
#[tokio::test]
async fn a_container_gone_with_its_entry_answers_that_the_entry_is_not_current() {
    let served = Served::library().await;
    served.delete_elsewhere("books/page-001.png").await;
    served.purge_served_container_of("books/page-001.png").await;
    let logs = CapturedLogs::capture();

    let (status, refusal) = body_of(served.get("/api/file?path=books/page-001.png").await).await;
    assert_eq!(status, 404);
    assert_eq!(refusal["error"], "no_such_entry");

    assert_eq!(catch_ups_for_a_fetch(&logs), 1, "{}", logs.text());
    assert_eq!(stale_refusals(&logs), ["not_found"], "{}", logs.text());
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(work["catalog"]["state"], "caught_up", "{work}");
}

// And where the catalog was not stale: a catalog at the head that names a
// Container Storage does not hold has met a Library that does not hold what it
// says. One catch-up, one more attempt, and the refusal is the answer — not
// another round.
#[tokio::test]
async fn a_container_gone_from_a_current_catalog_is_refused_after_one_catch_up() {
    let served = Served::library().await;
    served.purge_served_container_of("books/page-001.png").await;
    let logs = CapturedLogs::capture();

    let answer = served.get("/api/file?path=books/page-001.png").await;
    assert!(
        answer.status().is_server_error(),
        "a Container the Library names and Storage does not hold is refused: {}",
        answer.status(),
    );

    assert_eq!(catch_ups_for_a_fetch(&logs), 1, "{}", logs.text());
    assert_eq!(stale_refusals(&logs), ["not_found"], "{}", logs.text());
}

/// Whether the fill the last opened file armed says the Keyring is short,
/// which is where a person who only opens files hears of it (spec: KL-15).
async fn says_short(served: &Served) -> bool {
    let (_, work) = body_of(served.get("/api/work").await).await;
    fill(&work)["findings"].as_array().is_some_and(|findings| {
        findings
            .iter()
            .any(|finding| finding["reason"] == "keyring_degraded")
    })
}

// A refresh that leaves the head where it was still leaves a whole set's key
// table kept: nothing a catch-up learns makes a whole set short, so the saving
// holds in the case that matters for reading (spec: KL-1).
#[tokio::test]
async fn a_refresh_that_advances_nothing_keeps_a_whole_sets_key_table() {
    let served = two_containers().await;
    open(&served, "solo/one.png", b"one").await;

    let (status, refreshed) = body_of(served.post("/api/refresh").await).await;
    assert_eq!(status, 200);
    assert_eq!(refreshed["advanced"], false);
    served.forget_reads();

    open(&served, "solo2/two.png", b"two").await;
    let asked = served.asked();
    assert_eq!(whole_reads(&asked), 0, "no Keyring read: {asked:?}");
}

/// How many findings the work answer carries beside its runs say the Keyring
/// is short: what the reads no fill carries said, a catch-up's among them
/// (spec: KL-15, LA-33).
async fn short_findings(served: &Served) -> usize {
    let (_, work) = body_of(served.get("/api/work").await).await;
    work["findings"].as_array().map_or(0, |findings| {
        findings
            .iter()
            .filter(|finding| finding["reason"] == "keyring_degraded")
            .count()
    })
}

// KL-15: a finding is reported by a run that read the set, and no run reports
// it without reading. The catch-up to a new head reads the set, finds it short
// and says so. The set is then repaired elsewhere under the same commitment — a
// repair rewrites replicas and leaves the head alone (spec: KL-13, KL-14) — and
// a refresh that advances nothing reads nothing. The fetch after it opens its
// Container with the envelope kept: it reads no replica, and so does not say
// the set is short again.
#[tokio::test]
async fn a_refresh_after_a_repair_elsewhere_stops_the_short_finding() {
    let served = two_containers().await;
    let lost = served.catch_up_to_a_degraded_keyring().await;
    assert_eq!(
        short_findings(&served).await,
        1,
        "the catch-up's read finds it short"
    );
    open(&served, "solo/one.png", b"one").await;
    assert!(
        !says_short(&served).await,
        "a fetch that read no replica says nothing of the set",
    );

    served.put_back(lost).await;
    let (status, refreshed) = body_of(served.post("/api/refresh").await).await;
    assert_eq!(status, 200);
    assert_eq!(refreshed["advanced"], false, "a repair commits nothing");
    served.forget_reads();

    open(&served, "solo2/two.png", b"two").await;
    let asked = served.asked();
    assert_eq!(served.keyring_reads(), 0, "no replica read: {asked:?}");
    assert!(!says_short(&served).await, "and so not said short again",);
    assert_eq!(
        short_findings(&served).await,
        1,
        "nothing beyond what the catch-up said"
    );
}

// The repair this device makes itself: a sync examines the committed set and
// repairs it before it commits (spec: KL-11, KL-13). Its commit is refused
// after that, so the commitment stays where it was with the set whole again.
// The finding came from the catch-up that read the set short; the fetch after
// the repair reads no replica and does not repeat it.
#[tokio::test]
async fn a_sync_that_repaired_the_set_stops_the_short_finding() {
    let served = two_containers().await;
    served.catch_up_to_a_degraded_keyring().await;
    assert_eq!(
        short_findings(&served).await,
        1,
        "the catch-up's read finds it short"
    );

    served.refuse_commits();
    served.upload("albums", &[("late.jpg", b"late")]).await;
    served.sync_idle().await;
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(
        sync(&work)["status"],
        "stopped",
        "the commit was refused after the repair: {work}",
    );
    served.forget_reads();

    open(&served, "solo2/two.png", b"two").await;
    let asked = served.asked();
    assert_eq!(served.keyring_reads(), 0, "no replica read: {asked:?}");
    assert!(!says_short(&served).await, "and so not said short again",);
}

// A catch-up's read of the set spans a sync that repairs it (spec: KL-13): the
// read is held inside Storage while the sync runs around it, examining and
// repairing the set and then refused its commit so the commitment stays where
// it was. The catch-up reports only what its read finds, which is the set as
// the repair left it, so no short finding is said; and the fetch after it opens
// its Container with the envelopes that catch-up kept, reading no replica and
// saying nothing of the set (spec: KL-15, KL-19).
#[tokio::test]
async fn a_fetch_overlapping_a_repairing_sync_does_not_bring_the_degraded_finding_back() {
    let served = two_containers().await;
    served.commit_elsewhere("elsewhere/new.png", b"new").await;
    served.degrade_the_keyring().await;

    // The refresh's catch-up replays the new head and then reads the Keyring
    // it names; that read waits inside Storage.
    served.hold_next_keyring_read();
    let (answer, ()) = tokio::join!(served.post("/api/refresh"), async {
        while served.held_reads() == 0 {
            tokio::task::yield_now().await;
        }
        served.refuse_commits();
        served.upload("albums", &[("late.jpg", b"late")]).await;
        served.sync_idle().await;
        served.release_storage();
    });
    assert_eq!(answer.status(), 200);
    let (_, work) = body_of(served.get("/api/work").await).await;
    assert_eq!(
        sync(&work)["status"],
        "stopped",
        "the commit was refused after the repair: {work}",
    );
    assert_eq!(
        short_findings(&served).await,
        0,
        "the catch-up read the set as the repair left it: {work}",
    );
    served.forget_reads();

    open(&served, "solo/one.png", b"one").await;
    open(&served, "solo2/two.png", b"two").await;
    let asked = served.asked();
    assert_eq!(served.keyring_reads(), 0, "no replica read: {asked:?}");
    assert!(
        !says_short(&served).await,
        "and found whole, so never said short",
    );
}

// A listing of a folder this device can fetch into reads the fronts of the
// Containers its Entries live in, so the first Entry opened after it costs its
// parcel and nothing else: no header, and no meta section (spec: FM-2, PK-16).
#[tokio::test]
async fn after_a_listing_the_first_entry_of_its_container_reads_its_parcel_alone() {
    let served = two_containers().await;

    let (status, _) = body_of(served.get("/api/list?path=solo").await).await;
    assert_eq!(status, 200);
    served.fronts_idle().await;
    let listed = served.asked();
    assert_eq!(
        whole_reads(&listed),
        0,
        "no Keyring read: the envelopes are kept (spec: KL-19): {listed:?}"
    );
    assert_eq!(
        listed.iter().filter(|asked| asked.is_header()).count(),
        1,
        "{listed:?}"
    );
    assert_eq!(
        listed.iter().filter(|asked| asked.is_meta()).count(),
        1,
        "{listed:?}"
    );
    assert!(
        !listed.iter().any(Asked::is_parcel),
        "a listing reads no parcel: {listed:?}",
    );
    served.forget_reads();

    open(&served, "solo/one.png", b"one").await;
    let asked = served.asked();
    assert_eq!(asked.len(), 1, "one read and no more: {asked:?}");
    assert!(asked[0].is_parcel(), "and it is the parcel: {asked:?}");
}

// The fronts a listing would read are kept already, so a second listing of
// the folder asks Storage for nothing at all.
#[tokio::test]
async fn a_listing_of_a_folder_whose_fronts_are_kept_reads_nothing_from_storage() {
    let served = Served::library().await;
    for (index, path) in ["scans/vol/000.jpg", "scans/vol/001.jpg"]
        .into_iter()
        .enumerate()
    {
        served
            .commit_elsewhere(path, &vec![0x40 + index as u8; 64 * 1024])
            .await;
    }
    served.pack_elsewhere("scans").await;
    served.start_up().await;

    assert_eq!(served.get("/api/list?path=scans/vol").await.status(), 200);
    served.fronts_idle().await;
    served.forget_reads();

    assert_eq!(served.get("/api/list?path=scans/vol").await.status(), 200);
    served.fronts_idle().await;
    assert_eq!(served.asked(), [], "nothing asked of Storage");
}

// The listing is the catalog's answer and does not wait for what it set going:
// with every read of Storage held, it is answered all the same, and the fronts
// are read once Storage answers again.
#[tokio::test]
async fn a_listing_answers_without_waiting_for_its_front_reads() {
    let served = two_containers().await;
    served.hold_storage();

    let (status, listing) = body_of(served.get("/api/list?path=solo").await).await;
    assert_eq!(status, 200);
    assert_eq!(listing["files"][0]["state"], "remote", "{listing}");
    while served.held_reads() == 0 {
        tokio::task::yield_now().await;
    }

    served.release_storage();
    served.fronts_idle().await;
    served.forget_reads();
    open(&served, "solo/one.png", b"one").await;
    let asked = served.asked();
    assert_eq!(asked.len(), 1, "the parcel alone: {asked:?}");
}

// A folder of loose files is a Container per file, and a listing of one reads
// the fronts of the first few in listing order rather than every one: a round
// of requests per file for a folder nobody may open anything in.
#[tokio::test]
async fn a_listing_reads_the_fronts_of_a_bounded_number_of_containers() {
    let served = Served::library().await;
    let loose = coffret_device::FRONTS_PER_LISTING + 1;
    for index in 0..loose {
        served
            .commit_elsewhere(&format!("loose/{index:03}.txt"), &[0x40 + index as u8])
            .await;
    }
    served.start_up().await;
    served.forget_reads();

    assert_eq!(served.get("/api/list?path=loose").await.status(), 200);
    served.fronts_idle().await;
    let listed = served.asked();
    assert_eq!(
        listed.iter().filter(|asked| asked.is_header()).count(),
        coffret_device::FRONTS_PER_LISTING,
        "{listed:?}",
    );
    assert_eq!(
        listed.iter().filter(|asked| asked.is_meta()).count(),
        coffret_device::FRONTS_PER_LISTING,
        "{listed:?}",
    );
}
