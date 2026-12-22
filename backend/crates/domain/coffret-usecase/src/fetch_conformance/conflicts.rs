use coffret_model::Mtime;

use crate::device_state::LocalEntryState;
use crate::entry_paths::entry_path;
use crate::fetch::{fetch_folders, Surfaced};
use crate::fetch_conformance::fetch_under_test::FetchUnderTest;
use crate::fetch_conformance::fixtures::{
    at, exists, keys, map, place, plant, read, request, scratch_left, sync_source, unplace, write,
    Planted, OLDER,
};
use crate::root_marker;

/// What the source device puts in the Library in these cases.
const HELD: &[u8] = b"what the Library holds";

/// A file this device did not place is reported and left exactly as it is.
///
/// The device has no materialization record for the path, so what stands there is
/// not its copy of anything — it may be a source file nobody has synced yet, and
/// overwriting it would destroy content the Library has never held. The one state
/// a fetch may claim is an empty path (spec: EP-10, EP-11), so this one is
/// reported and passed over.
///
/// Reported, not skipped: a run that returned success with this file untouched
/// and said nothing would leave the user believing the folder is a copy of the
/// Library.
pub async fn a_foreign_file_is_surfaced_and_left_untouched(fixture: &FetchUnderTest) {
    let keys = keys();
    map(
        fixture.source(),
        fixture.fs(),
        None,
        fixture.source_folder(),
    )
    .await;
    map(
        fixture.target(),
        fixture.fs(),
        None,
        fixture.target_folder(),
    )
    .await;

    write(fixture.fs(), fixture.source_folder(), "a.jpg", HELD);
    write(
        fixture.fs(),
        fixture.source_folder(),
        "b.jpg",
        b"a file with a clear path",
    );
    sync_source(fixture, &keys, 1).await;

    let mine = b"bytes this device happens to have at that path".as_slice();
    let occupied = place(fixture.fs(), fixture.target_folder(), "a.jpg", mine);

    let outcome = fetch_folders(request(fixture.store(), fixture, &keys, 2))
        .await
        .unwrap_or_else(|error| panic!("a fetch meeting a foreign file must succeed: {error}"));

    assert_eq!(
        outcome.fetched,
        vec![entry_path("b.jpg")],
        "the path nothing occupied was placed, and only that one",
    );
    assert_eq!(
        outcome.surfaced,
        vec![Surfaced::ForeignFile {
            path: entry_path("a.jpg"),
        }],
    );
    assert_eq!(
        read(fixture.fs(), &occupied),
        mine,
        "byte for byte as it was"
    );
    assert!(
        fixture
            .target()
            .local_entry_at(&entry_path("a.jpg"))
            .await
            .expect("asking the target catalog for a local row must succeed")
            .is_none(),
        "a fetch that placed nothing invents no claim to have placed it (spec: EP-10)",
    );
    assert_eq!(scratch_left(fixture.fs(), fixture.target_folder()), 0);
}

/// A file this device placed and has since changed is reported and left alone.
///
/// The record says the device materialized the path, and the file no longer
/// matches what it wrote down — which makes this a pending local change the sync
/// flow owns, either a modification to offer the Library or a deletion to report
/// (spec: EP-10). A fetch that wrote over it would quietly undo work, so it
/// reports and stops (spec: EP-11).
pub async fn a_locally_changed_file_is_surfaced_and_left_untouched(fixture: &FetchUnderTest) {
    let keys = keys();
    map(
        fixture.source(),
        fixture.fs(),
        None,
        fixture.source_folder(),
    )
    .await;
    map(
        fixture.target(),
        fixture.fs(),
        None,
        fixture.target_folder(),
    )
    .await;

    write(fixture.fs(), fixture.source_folder(), "a.jpg", HELD);
    sync_source(fixture, &keys, 1).await;

    let first = fetch_folders(request(fixture.store(), fixture, &keys, 2))
        .await
        .expect("a first fetch must succeed");
    assert_eq!(first.fetched.len(), 1);

    let changed = b"what this device did with it afterwards".as_slice();
    let placed = place(fixture.fs(), fixture.target_folder(), "a.jpg", changed);

    let outcome = fetch_folders(request(fixture.store(), fixture, &keys, 3))
        .await
        .unwrap_or_else(|error| panic!("a fetch meeting a local change must succeed: {error}"));

    assert!(outcome.fetched.is_empty());
    assert!(
        outcome.containers.is_empty(),
        "nothing was selected, so nothing was fetched",
    );
    assert_eq!(
        outcome.surfaced,
        vec![Surfaced::LocallyChanged {
            path: entry_path("a.jpg"),
        }],
    );
    assert_eq!(
        read(fixture.fs(), &placed),
        changed,
        "byte for byte as it was"
    );
    assert_eq!(scratch_left(fixture.fs(), fixture.target_folder()), 0);
}

/// A deletion this device witnessed is reported and the file is not put back.
///
/// The row records that this device had the file and lost it, which is the one
/// shape a local deletion takes (spec: EP-10). Restoring it is an explicit
/// operation — the mirror of propagating the deletion on the sync side — and a
/// fetch that inferred it from the row would undo a deletion the user made.
///
/// The finding comes back on every later run, because nothing about the row
/// changed.
pub async fn a_witnessed_deletion_is_surfaced_and_not_refetched(fixture: &FetchUnderTest) {
    let keys = keys();
    map(
        fixture.source(),
        fixture.fs(),
        None,
        fixture.source_folder(),
    )
    .await;
    map(
        fixture.target(),
        fixture.fs(),
        None,
        fixture.target_folder(),
    )
    .await;

    write(fixture.fs(), fixture.source_folder(), "a.jpg", HELD);
    sync_source(fixture, &keys, 1).await;

    let placed = fetch_folders(request(fixture.store(), fixture, &keys, 2))
        .await
        .expect("a first fetch must succeed");
    assert_eq!(placed.fetched.len(), 1);

    // The device notices the file is gone. A scan is what would do this in
    // production; the row it leaves is what the fetch reads.
    unplace(fixture.fs(), &fixture.target_folder().join("a.jpg"));
    fixture
        .target()
        .mark_absent(&entry_path("a.jpg"), at(3))
        .await
        .expect("recording a witnessed deletion must succeed");

    let outcome = fetch_folders(request(fixture.store(), fixture, &keys, 4))
        .await
        .unwrap_or_else(|error| {
            panic!("a fetch meeting a witnessed deletion must succeed: {error}")
        });

    assert!(outcome.fetched.is_empty());
    assert!(outcome.containers.is_empty());
    assert_eq!(
        outcome.surfaced,
        vec![Surfaced::WitnessedDeletion {
            path: entry_path("a.jpg"),
        }],
    );
    assert!(
        !exists(fixture.fs(), &fixture.target_folder().join("a.jpg")),
        "the file stays gone: putting it back is an explicit operation",
    );

    let local = fixture
        .target()
        .local_entry_at(&entry_path("a.jpg"))
        .await
        .expect("asking the target catalog for a local row must succeed")
        .expect("the row outlives the file it was made for");
    assert_eq!(
        local.state,
        LocalEntryState::Absent,
        "so every later run reports the same finding",
    );

    let again = fetch_folders(request(fixture.store(), fixture, &keys, 5))
        .await
        .expect("a third fetch must succeed");
    assert_eq!(again.surfaced, outcome.surfaced);
}

/// An Entry Path carrying the reserved management area is reported, and the rest
/// of the run is placed.
///
/// `.coffret` is the device's own folder inside a mapped root, reserved by name
/// at any depth: a scan never enters it and never reports anything under it, and
/// nothing is ever placed at a path carrying it (spec: EP-14). What the two
/// halves of that rule defend against is not the same thing. The scan's half
/// keeps this device from offering its own bookkeeping to the Library; this half
/// keeps a path *another* device committed from being written into the folder
/// this device keeps for itself — where a later scan would never look at it
/// again, and where, at the marker's own name, it would take the mapped root's
/// identity away (spec: EP-13).
///
/// So the Entry is planted rather than synced. No scan of this device produces
/// such a path: the scan's half of EP-14 steps over the name wherever it meets
/// it, a folder somebody made by hand included. And that is exactly the point —
/// the Library is shared, and an older build that does not know the reservation
/// can commit one. Reported and not skipped, on the posture EP-4 sets: a run
/// that passed over it in silence would leave the user believing the folder is
/// a copy of the Library.
///
/// Both spellings of the name are planted: the reserved one, and one that only
/// folds to it under ASCII case folding. A placement refuses either, and the
/// same way — see `RESERVED_FOLDED` at the foot of this module.
pub async fn a_reserved_component_is_surfaced_and_nothing_is_placed(fixture: &FetchUnderTest) {
    let keys = keys();
    map(
        fixture.source(),
        fixture.fs(),
        None,
        fixture.source_folder(),
    )
    .await;
    map(
        fixture.target(),
        fixture.fs(),
        None,
        fixture.target_folder(),
    )
    .await;

    write(
        fixture.fs(),
        fixture.source_folder(),
        "albums/spring.jpg",
        HELD,
    );
    sync_source(fixture, &keys, 1).await;

    for path in [RESERVED, RESERVED_FOLDED] {
        plant(
            fixture.store(),
            fixture.source(),
            &keys,
            Planted {
                path,
                content: b"what another device committed under the reserved name",
                mtime: Mtime::from_unix_seconds(OLDER),
                real: true,
                actual_content: None,
                meta_len: None,
                short_by: None,
                misrecorded: false,
                unheld: None,
            },
        )
        .await;
    }

    // The marker the mapping was recorded against, read before the run so that
    // the comparison afterwards is against what was really there.
    let marker = fixture
        .target_folder()
        .join(root_marker::MANAGEMENT_AREA)
        .join(root_marker::MARKER_FILE);
    let registered = read(fixture.fs(), &marker);

    let outcome = fetch_folders(request(fixture.store(), fixture, &keys, 2))
        .await
        .unwrap_or_else(|error| {
            panic!("a fetch meeting a reserved component must succeed: {error}")
        });

    assert_eq!(
        outcome.fetched,
        vec![entry_path("albums/spring.jpg")],
        "the ordinary Entry was placed, and the refusal cost it nothing",
    );
    assert_eq!(
        outcome.surfaced,
        vec![
            Surfaced::ReservedComponent {
                path: entry_path(RESERVED_FOLDED),
            },
            Surfaced::ReservedComponent {
                path: entry_path(RESERVED),
            },
        ],
    );

    for path in [RESERVED, RESERVED_FOLDED] {
        assert!(
            !exists(fixture.fs(), &fixture.target_folder().join(path)),
            "nothing was placed under the name coffret keeps for itself, at {path}",
        );
    }
    assert_eq!(
        read(fixture.fs(), &marker),
        registered,
        "and the root's own identity is byte for byte as it was (spec: EP-13)",
    );
    assert!(
        fixture
            .target()
            .local_entry_at(&entry_path(RESERVED))
            .await
            .expect("asking the target catalog for a local row must succeed")
            .is_none(),
        "a fetch that placed nothing invents no claim to have placed it (spec: EP-10)",
    );
    assert_eq!(scratch_left(fixture.fs(), fixture.target_folder()), 0);
}

/// An Entry whose place is inside a folder a desktop keeps its trash in,
/// directly under the mapped root, is reported and nothing is placed there; the
/// same name deeper down is an ordinary folder and is fetched into.
///
/// No scan enters such a folder (spec: EP-16), so a file placed there would be
/// one this device's next sync never sees again — and, its record saying
/// present, would read as deleted locally on every run after. Planted rather
/// than synced for the reason the reserved case gives: no scan of this device
/// produces such a path, but another device, or a build before the rule, can
/// have committed one. Reported as the folder that stopped the place, on the
/// posture EP-4 sets, and the rest of the run is placed.
pub async fn a_place_in_a_desktop_trash_folder_is_surfaced_and_nothing_is_placed(
    fixture: &FetchUnderTest,
) {
    let keys = keys();
    map(
        fixture.source(),
        fixture.fs(),
        None,
        fixture.source_folder(),
    )
    .await;
    map(
        fixture.target(),
        fixture.fs(),
        None,
        fixture.target_folder(),
    )
    .await;

    write(
        fixture.fs(),
        fixture.source_folder(),
        "albums/spring.jpg",
        HELD,
    );
    sync_source(fixture, &keys, 1).await;

    for path in [IN_TRASH, IN_VOLUME_TRASH, BELOW_TOP] {
        plant(
            fixture.store(),
            fixture.source(),
            &keys,
            Planted {
                path,
                content: b"what another device committed in a trash folder",
                mtime: Mtime::from_unix_seconds(OLDER),
                real: true,
                actual_content: None,
                meta_len: None,
                short_by: None,
                misrecorded: false,
                unheld: None,
            },
        )
        .await;
    }

    let outcome = fetch_folders(request(fixture.store(), fixture, &keys, 2))
        .await
        .unwrap_or_else(|error| {
            panic!("a fetch meeting a desktop trash folder must succeed: {error}")
        });

    let mut fetched = outcome.fetched.clone();
    fetched.sort();
    assert_eq!(
        fetched,
        vec![entry_path(BELOW_TOP), entry_path("albums/spring.jpg")],
        "the ordinary Entries were placed, the one below the top included",
    );
    let mut surfaced = outcome.surfaced.clone();
    surfaced.sort_by(|a, b| a.path().cmp(b.path()));
    assert_eq!(
        surfaced,
        vec![
            Surfaced::UnreachablePlace {
                path: entry_path(IN_TRASH),
                stopped_at: fixture.target_folder().join(".Trash-1000"),
            },
            Surfaced::UnreachablePlace {
                path: entry_path(IN_VOLUME_TRASH),
                stopped_at: fixture.target_folder().join(".Trashes"),
            },
        ],
        "each is reported with the trash folder that stopped it",
    );

    for path in [IN_TRASH, IN_VOLUME_TRASH] {
        assert!(
            !exists(fixture.fs(), &fixture.target_folder().join(path)),
            "nothing was placed in the desktop's trash, at {path}",
        );
        assert!(
            fixture
                .target()
                .local_entry_at(&entry_path(path))
                .await
                .expect("asking the target catalog for a local row must succeed")
                .is_none(),
            "and no claim to have placed it (spec: EP-10)",
        );
    }
    assert_eq!(scratch_left(fixture.fs(), fixture.target_folder()), 0);
}

/// Where the trash case plants an Entry inside the freedesktop.org per-user
/// trash at the mapped root's top.
const IN_TRASH: &str = ".Trash-1000/files/a.jpg";

/// And one inside the trash macOS keeps at a volume's top.
const IN_VOLUME_TRASH: &str = ".Trashes/501/b.jpg";

/// And the per-user name one folder down, which is the person's own.
const BELOW_TOP: &str = "albums/.Trash-1000/c.jpg";

/// The Entry Path the reserved case plants: the reserved name below an ordinary
/// folder, which is where a check that only read the first component would miss
/// it.
const RESERVED: &str = "albums/.coffret/root";

/// And the same path spelled so that it only *folds* to the reserved name.
///
/// This site refuses either way, so the asymmetry EP-14 draws elsewhere — the
/// exact name stepped over, a fold of it reported — leaves nothing to draw
/// here: on a case-folding volume the place a fetch would write is inside the
/// management area whichever of the two the path spells, and on every other
/// volume it is a folder of the person's own that no scan will ever carry back.
const RESERVED_FOLDED: &str = "albums/.COFFRET/root";
