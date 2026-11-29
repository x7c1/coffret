use std::num::NonZeroU64;

use coffret_model::{ContainerAddition, ContainerKind, EntryPath};

use crate::committed_batch::CommittedBatch;
use crate::device_state::{KeptPiece, KeptPieceList};
use crate::generations::generation;
use crate::index::Index;
use crate::index_conformance::fixtures::{
    addition, container_id, path, record, snapshot, snapshot_name,
};
use crate::index_conformance::index_under_test::IndexUnderTest;
use crate::index_conformance::renames::{rename, renaming};
use crate::snapshot_pieces::{cut, recut, NextPiece, PiecePolicy};

/// A digest no two pieces of a case share, told apart by `seed`.
fn digest(seed: u64) -> String {
    format!("{seed:064x}")
}

/// A piece starting at `first`, of `count` Entries, first written at
/// `written`.
fn piece(first: &str, count: u64, written: u64, seed: u64) -> KeptPiece {
    KeptPiece::new(
        path(first),
        generation(written),
        &digest(seed),
        NonZeroU64::new(count).expect("a fixture's piece holds an Entry"),
    )
    .expect("a fixture's digest is 64 lowercase hex characters")
}

/// The list of the manifest at `at` of pieces starting at each of `firsts`,
/// two Entries each.
fn list(at: u64, firsts: &[&str]) -> KeptPieceList {
    KeptPieceList::new(
        generation(at),
        firsts
            .iter()
            .zip(1..)
            .map(|(first, seed)| piece(first, 2, at, seed))
            .collect(),
    )
    .expect("a fixture's pieces are in path order")
}

/// One Container of `seed` holding an Entry at each of `paths`.
fn holding(seed: u8, paths: &[&str]) -> ContainerAddition {
    addition(seed, ContainerKind::Pack, paths)
}

/// The Library of three Containers whose Entries are `a.jpg`, `b.jpg`;
/// `m.jpg`, `n.jpg`; and `t.jpg`, `u.jpg`, in that order.
fn three_ranges() -> Vec<ContainerAddition> {
    vec![
        holding(1, &["a.jpg", "b.jpg"]),
        holding(2, &["m.jpg", "n.jpg"]),
        holding(3, &["t.jpg", "u.jpg"]),
    ]
}

/// The first paths of the ranges `index` holds marked changed.
async fn changed(index: &dyn Index) -> Vec<String> {
    index
        .kept_pieces()
        .await
        .expect("reading the kept pieces must succeed")
        .expect("the case keeps a list")
        .changed
        .iter()
        .map(|first| first.as_str().to_owned())
        .collect()
}

/// Keeps the list of three ranges again at `at`, which clears the marks.
async fn keep_again(index: &dyn Index, at: u64) {
    assert!(
        index
            .keep_pieces(list(at, &["a.jpg", "m.jpg", "t.jpg"]))
            .await
            .expect("keeping the pieces must succeed"),
        "the catalog stands at {at}"
    );
    assert!(changed(index).await.is_empty(), "keeping clears every mark");
}

/// An Index keeps no pieces until it is given a list of the checkpoint it
/// stands at, and then keeps that list and no marks; a list of another
/// checkpoint is not kept, and a list of no pieces reads as none (spec: FM-16,
/// CK-7).
///
/// No list is every range changed, which is what an Index laid out before
/// pieces were kept answers too.
pub async fn no_pieces_are_kept_until_a_list_of_the_checkpoint_is(fixture: &IndexUnderTest) {
    let index = fixture.index();
    assert_eq!(
        index.kept_pieces().await.expect("reading must succeed"),
        None
    );
    assert!(
        !index
            .keep_pieces(list(4, &["a.jpg"]))
            .await
            .expect("keeping must succeed"),
        "a catalog standing at no committed state keeps none"
    );

    index
        .restore(snapshot(4, three_ranges(), None))
        .await
        .expect("restoring a Snapshot must succeed");
    assert_eq!(
        index.kept_pieces().await.expect("reading must succeed"),
        None,
        "a restore keeps no list"
    );
    for other in [3, 5] {
        assert!(
            !index
                .keep_pieces(list(other, &["a.jpg", "m.jpg", "t.jpg"]))
                .await
                .expect("keeping must succeed"),
            "a list of the checkpoint at {other} is not kept at 4"
        );
    }
    assert_eq!(
        index.kept_pieces().await.expect("reading must succeed"),
        None
    );

    let kept = list(4, &["a.jpg", "m.jpg", "t.jpg"]);
    assert!(index
        .keep_pieces(kept.clone())
        .await
        .expect("keeping must succeed"));
    let read = index
        .kept_pieces()
        .await
        .expect("reading must succeed")
        .expect("the list is kept");
    assert_eq!(read.list, kept, "the list reads back as it was kept");
    assert!(read.changed.is_empty(), "and nothing is marked yet");

    assert!(index
        .keep_pieces(list(4, &[]))
        .await
        .expect("keeping must succeed"));
    assert_eq!(
        index.kept_pieces().await.expect("reading must succeed"),
        None,
        "a list of no pieces reads as none kept"
    );
}

/// A replay marks, with the record, the range each path it changes falls in:
/// an addition's, a removal's, both sides of a rename's, the first range for a
/// path before every piece and the last for one after; a refused record marks
/// nothing; and this device's own commit, applied by its refresh, marks the
/// same way (spec: FM-15, FM-16).
pub async fn a_replay_marks_the_ranges_it_changes(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .restore(snapshot(4, three_ranges(), None))
        .await
        .expect("restoring a Snapshot must succeed");
    keep_again(index, 4).await;

    index
        .apply(record(5, vec![holding(4, &["o.jpg"])], vec![]))
        .await
        .expect("an addition must apply");
    assert_eq!(changed(index).await, ["m.jpg"], "the addition's range");
    keep_again(index, 5).await;

    index
        .apply(record(6, vec![], vec![container_id(1)]))
        .await
        .expect("a removal must apply");
    assert_eq!(changed(index).await, ["a.jpg"], "the removal's range");
    keep_again(index, 6).await;

    index
        .apply(renaming(
            record(7, vec![], vec![]),
            vec![rename(3, 1, "c.jpg")],
        ))
        .await
        .expect("a rename must apply");
    assert_eq!(
        changed(index).await,
        ["a.jpg", "t.jpg"],
        "the range renamed into and the one renamed out of"
    );
    keep_again(index, 7).await;

    index
        .apply(record(8, vec![holding(5, &["0.jpg", "z.jpg"])], vec![]))
        .await
        .expect("an addition must apply");
    assert_eq!(
        changed(index).await,
        ["a.jpg", "t.jpg"],
        "a path before every piece falls in the first, one after every piece in the last"
    );
    keep_again(index, 8).await;

    index
        .apply(record(8, vec![holding(6, &["p.jpg"])], vec![]))
        .await
        .expect_err("a record already applied is refused");
    index
        .apply(renaming(
            record(9, vec![holding(7, &["q.jpg"])], vec![]),
            vec![rename(2, 0, "z.jpg")],
        ))
        .await
        .expect_err("a rename onto a standing Entry is refused");
    assert!(
        changed(index).await.is_empty(),
        "a refused record marks nothing"
    );

    index
        .refresh(CommittedBatch {
            record: record(9, vec![holding(8, &["p.jpg"])], vec![]),
            materialized: Vec::new(),
            released: Vec::new(),
        })
        .await
        .expect("this device's own commit must refresh");
    assert_eq!(
        changed(index).await,
        ["m.jpg"],
        "the range this device's own commit adds to"
    );
}

/// A restore marks the range of each path whose Entry the Snapshot changes,
/// and leaves a range it holds as the catalog did unmarked (spec: FM-16).
pub async fn a_restore_marks_only_the_ranges_it_changes(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .restore(snapshot(4, three_ranges(), None))
        .await
        .expect("restoring a Snapshot must succeed");
    keep_again(index, 4).await;

    let replaced = || {
        vec![
            holding(1, &["a.jpg", "b.jpg"]),
            holding(2, &["m.jpg", "n.jpg"]),
            holding(4, &["t.jpg", "v.jpg"]),
        ]
    };
    index
        .restore(snapshot(6, replaced(), None))
        .await
        .expect("restoring a later Snapshot must succeed");
    assert_eq!(
        changed(index).await,
        ["t.jpg"],
        "only the range whose Entries the Snapshot replaced"
    );
    index
        .restore(snapshot(7, replaced(), None))
        .await
        .expect("restoring the same catalog must succeed");
    assert_eq!(
        changed(index).await,
        ["t.jpg"],
        "a Snapshot of the same catalog changes no range"
    );
}

/// Adopting a checkpoint leaves an Index the pieces it is made of: a
/// manifest's list with no range marked changed, whatever the Index kept and
/// marked before, and none at all for a whole Snapshot — every range changed
/// (spec: CK-9, FM-16).
///
/// Adoption is a restore and then the list kept at the checkpoint restored,
/// which a catch-up does in that order; a list of no pieces is what it keeps
/// for a whole Snapshot.
pub async fn an_adopted_checkpoint_leaves_the_pieces_it_is_made_of(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .restore(snapshot(4, three_ranges(), None))
        .await
        .expect("restoring a Snapshot must succeed");
    keep_again(index, 4).await;
    index
        .apply(record(5, vec![holding(4, &["o.jpg"])], vec![]))
        .await
        .expect("an addition must apply");
    assert_eq!(changed(index).await, ["m.jpg"], "a range is marked");

    // A manifest of a later head: its pieces, and no range changed.
    let later = || {
        vec![
            holding(1, &["a.jpg", "b.jpg"]),
            holding(2, &["m.jpg", "n.jpg"]),
            holding(4, &["t.jpg", "v.jpg"]),
        ]
    };
    index
        .restore(snapshot(7, later(), Some(snapshot_name(7))))
        .await
        .expect("adopting a later Snapshot must succeed");
    let manifest = list(7, &["a.jpg", "m.jpg", "t.jpg"]);
    assert!(index
        .keep_pieces(manifest.clone())
        .await
        .expect("keeping the manifest's pieces must succeed"));
    let kept = index
        .kept_pieces()
        .await
        .expect("reading the kept pieces must succeed")
        .expect("the manifest's pieces are kept");
    assert_eq!(kept.list, manifest, "the list is the manifest's");
    assert!(kept.changed.is_empty(), "and no range is marked changed");

    // A whole Snapshot of a later head still: no pieces, every range changed.
    index
        .restore(snapshot(9, later(), Some(snapshot_name(9))))
        .await
        .expect("adopting a whole Snapshot must succeed");
    assert!(index
        .keep_pieces(list(9, &[]))
        .await
        .expect("keeping no pieces must succeed"));
    assert_eq!(
        index
            .kept_pieces()
            .await
            .expect("reading the kept pieces must succeed"),
        None,
        "a whole Snapshot leaves no piece kept, which is every range changed",
    );
}

/// The paths of `index`'s Entries from `from` on and before `before`.
async fn between(index: &dyn Index, from: Option<&str>, before: Option<&str>) -> Vec<String> {
    let (from, before) = (from.map(path), before.map(path));
    index
        .entries_between(from.as_ref(), before.as_ref())
        .await
        .expect("reading a range must succeed")
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect()
}

/// The Entries of a range are the ones from its first path on and before the
/// next range's, in Entry Path order, either side left open where it is not
/// given (spec: EP-3, FM-16).
pub async fn the_entries_between_two_paths_are_listed_in_order(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .restore(snapshot(4, three_ranges(), None))
        .await
        .expect("restoring a Snapshot must succeed");
    assert_eq!(
        between(index, Some("b.jpg"), Some("t.jpg")).await,
        ["b.jpg", "m.jpg", "n.jpg"]
    );
    assert_eq!(
        between(index, None, Some("m.jpg")).await,
        ["a.jpg", "b.jpg"]
    );
    assert_eq!(
        between(index, Some("c.jpg"), None).await,
        ["m.jpg", "n.jpg", "t.jpg", "u.jpg"],
        "a bound need not be a path the catalog holds"
    );
    assert_eq!(
        between(index, None, None).await,
        ["a.jpg", "b.jpg", "m.jpg", "n.jpg", "t.jpg", "u.jpg"]
    );
    assert!(between(index, Some("n.jpg"), Some("n.jpg"))
        .await
        .is_empty());
}

/// A rule small enough that a few dozen Entries make many pieces.
const SMALL: PiecePolicy = PiecePolicy {
    min_entries: 2,
    max_entries: 6,
    boundary_divisor: 3,
};

/// The Container of `seed` holding `count` Entries under `folder`.
fn folder(seed: u8, folder: &str, count: usize) -> ContainerAddition {
    let paths: Vec<String> = (0..count)
        .map(|page| format!("{folder}/p{page}.jpg"))
        .collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    holding(seed, &paths)
}

/// The paths of each piece of `pieces`, a kept one's read off the catalog by
/// its range, which runs to the next piece's first path.
async fn expanded(index: &dyn Index, pieces: &[NextPiece]) -> Vec<Vec<EntryPath>> {
    let mut paths = Vec::with_capacity(pieces.len());
    for (position, one) in pieces.iter().enumerate() {
        let held: Vec<EntryPath> = match one {
            NextPiece::Kept(kept) => {
                let before = pieces.get(position + 1).map(NextPiece::first_path);
                let from = (position > 0).then(|| kept.first_path());
                index
                    .entries_between(from, before)
                    .await
                    .expect("reading a range must succeed")
                    .iter()
                    .map(|entry| entry.path().clone())
                    .collect()
            }
            NextPiece::Cut(piece) => piece
                .entries()
                .iter()
                .map(|entry| entry.path().clone())
                .collect(),
        };
        assert_eq!(held.len() as u64, one.entry_count(), "piece {position}");
        paths.push(held);
    }
    paths
}

/// Recuts `index`'s pieces, checks them against a cut of the whole catalog
/// from scratch, and keeps them; answers how many were kept as they were.
async fn recut_and_keep(index: &dyn Index, step: &str, seed: &mut u64) -> usize {
    let marks_before = index
        .kept_pieces()
        .await
        .expect("reading must succeed")
        .map(|kept| kept.changed);
    let next = recut(index, SMALL)
        .await
        .expect("recutting must succeed")
        .expect("nothing moves the catalog meanwhile");
    let scratch = cut(
        index
            .entries_under(None)
            .await
            .expect("reading the catalog must succeed")
            .into_iter()
            .map(|entry| entry.path().clone()),
        |path| path,
        SMALL,
    );
    assert_eq!(
        expanded(index, &next.pieces).await,
        scratch,
        "{step}: the recut pieces are a cut from scratch"
    );
    assert_eq!(
        index
            .kept_pieces()
            .await
            .expect("reading must succeed")
            .map(|kept| kept.changed),
        marks_before,
        "{step}: a recut clears no mark"
    );

    let at = next.checkpoint.head_generation();
    let mut reused = 0;
    let pieces = next
        .pieces
        .iter()
        .map(|one| match one {
            NextPiece::Kept(kept) => {
                reused += 1;
                kept.clone()
            }
            NextPiece::Cut(piece) => {
                *seed += 1;
                KeptPiece::new(
                    one.first_path().clone(),
                    at,
                    &digest(*seed),
                    NonZeroU64::new(piece.entries().len() as u64).expect("a piece holds an Entry"),
                )
                .expect("a fixture's digest is valid")
            }
        })
        .collect();
    assert!(index
        .keep_pieces(KeptPieceList::new(at, pieces).expect("the recut pieces are in order"))
        .await
        .expect("keeping must succeed"));
    reused
}

/// Recutting only the ranges marked changed gives the list a cut of the whole
/// catalog from scratch gives, after additions, removals, renames and a
/// restore, and keeps the pieces of the ranges nothing touched (spec: FM-16).
pub async fn a_recut_reaches_the_pieces_a_cut_from_scratch_does(fixture: &IndexUnderTest) {
    let index = fixture.index();
    let mut seed = 0;
    let library: Vec<ContainerAddition> = (1..=12)
        .map(|shelf| folder(shelf, &format!("s{shelf:02}"), 8))
        .collect();
    index
        .restore(snapshot(4, library, None))
        .await
        .expect("restoring a Snapshot must succeed");
    assert_eq!(
        recut_and_keep(index, "no list kept", &mut seed).await,
        0,
        "with no list every range is cut"
    );

    index
        .apply(record(5, vec![folder(20, "s03/q", 5)], vec![]))
        .await
        .expect("an addition must apply");
    let after_addition = recut_and_keep(index, "an addition", &mut seed).await;
    assert!(after_addition > 0, "the ranges an addition misses are kept");

    index
        .apply(record(6, vec![], vec![container_id(7)]))
        .await
        .expect("a removal must apply");
    assert!(recut_and_keep(index, "a removal", &mut seed).await > 0);

    index
        .apply(renaming(
            record(7, vec![], vec![]),
            vec![rename(9, 0, "s01/z.jpg"), rename(10, 3, "s12/a.jpg")],
        ))
        .await
        .expect("the renames must apply");
    assert!(recut_and_keep(index, "two renames", &mut seed).await > 0);

    index
        .apply(record(
            8,
            vec![folder(21, "0", 3), folder(22, "zz", 9)],
            vec![container_id(1), container_id(12)],
        ))
        .await
        .expect("a record at both ends must apply");
    recut_and_keep(index, "changes at both ends", &mut seed).await;

    let restored: Vec<ContainerAddition> = [2, 3, 4, 5, 6, 8, 9, 10]
        .into_iter()
        .map(|shelf| folder(shelf, &format!("s{shelf:02}"), 8))
        .chain([folder(30, "s05/x", 4)])
        .collect();
    index
        .restore(snapshot(9, restored, None))
        .await
        .expect("restoring a later Snapshot must succeed");
    recut_and_keep(index, "a restore", &mut seed).await;

    let unchanged = index
        .kept_pieces()
        .await
        .expect("reading must succeed")
        .map(|kept| kept.list.pieces().len())
        .unwrap_or(0);
    assert_eq!(
        recut_and_keep(index, "nothing changed", &mut seed).await,
        unchanged,
        "with nothing marked every piece is kept"
    );
}
