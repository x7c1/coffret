use std::collections::BTreeSet;

use coffret_model::EntryPath;

use super::{cut, is_boundary, PiecePolicy};
use crate::entry_paths::entry_path;

/// The pages of `books` books of `pages` pages each, under `shelves` shelves,
/// in Entry Path order.
fn library(shelves: usize, books: usize, pages: usize) -> Vec<EntryPath> {
    let mut paths = Vec::with_capacity(shelves * books * pages);
    for shelf in 0..shelves {
        for book in 0..books {
            paths.extend(book_at(&format!("shelf-{shelf:03}/book-{book:03}"), pages));
        }
    }
    paths
}

/// The `pages` pages of the book at `folder`, in Entry Path order.
fn book_at(folder: &str, pages: usize) -> Vec<EntryPath> {
    (0..pages)
        .map(|page| entry_path(format!("{folder}/page-{page:04}.jpg")))
        .collect()
}

/// `paths` cut by the default rule.
fn pieces(paths: &[EntryPath]) -> Vec<Vec<EntryPath>> {
    cut(paths.iter().cloned(), |path| path, PiecePolicy::default())
}

/// A boundary is the hash of the path's bytes and nothing else, so the same
/// paths are boundaries on every run and every device: these answers are
/// pinned, and a change of the hash or its reading shows here first.
#[test]
fn a_boundary_is_a_property_of_the_path_alone() {
    let boundaries: Vec<String> = library(1, 10, 1_000)
        .into_iter()
        .filter(|path| is_boundary(path, PiecePolicy::default().boundary_divisor))
        .take(3)
        .map(|path| path.as_str().to_owned())
        .collect();
    assert_eq!(
        boundaries,
        [
            "shelf-000/book-005/page-0016.jpg",
            "shelf-000/book-006/page-0880.jpg",
            "shelf-000/book-006/page-0884.jpg",
        ],
        "the first three boundaries of the catalog"
    );
}

/// One catalog is cut into the same pieces on every run.
#[test]
fn one_catalog_is_cut_the_same_way_every_time() {
    let paths = library(4, 50, 120);
    assert_eq!(pieces(&paths), pieces(&paths));
    let counts: Vec<usize> = pieces(&paths).iter().take(4).map(Vec::len).collect();
    assert_eq!(
        counts,
        [617, 5_724, 1_145, 2_908],
        "the first pieces' sizes, pinned"
    );
}

/// Every piece but the last holds between the minimum and the maximum, the
/// last no more than the maximum, and they average some two thousand Entries
/// (spec: FM-16).
#[test]
fn the_pieces_stay_within_their_bounds_and_average_two_thousand() {
    let policy = PiecePolicy::default();
    let paths = library(10, 100, 100);
    let cut = pieces(&paths);
    let (last, rest) = cut.split_last().expect("a catalog of Entries has pieces");
    for (index, piece) in rest.iter().enumerate() {
        assert!(
            (policy.min_entries..=policy.max_entries).contains(&piece.len()),
            "piece {index} holds {}",
            piece.len()
        );
    }
    assert!(!last.is_empty() && last.len() <= policy.max_entries);
    let average = paths.len() / cut.len();
    assert!(
        (1_700..=2_400).contains(&average),
        "{} pieces of {average} Entries on average",
        cut.len()
    );
    assert_eq!(
        cut.concat(),
        paths,
        "the pieces hold every path once, in order"
    );
}

/// The pieces of `before` that `after` no longer has.
fn replaced(before: &[Vec<EntryPath>], after: &[Vec<EntryPath>]) -> usize {
    let kept: BTreeSet<&Vec<EntryPath>> = after.iter().collect();
    before.iter().filter(|piece| !kept.contains(piece)).count()
}

/// Adding a book — a run of consecutive paths — anywhere in the catalog
/// changes at most the piece it lands in and the one after it: every other
/// boundary is where it was. Taking one away does the same.
#[test]
fn adding_or_removing_a_book_changes_at_most_two_pieces() {
    let shelves = 4;
    let books = 60;
    let paths = library(shelves, books, 100);
    let before = pieces(&paths);
    for shelf in 0..shelves {
        for book in (0..books).step_by(7) {
            for pages in [1, 40, 300, 2_500] {
                let folder = format!("shelf-{shelf:03}/book-{book:03}-added");
                let mut added: Vec<EntryPath> = paths
                    .iter()
                    .cloned()
                    .chain(book_at(&folder, pages))
                    .collect();
                added.sort();
                let after = pieces(&added);
                assert!(
                    replaced(&before, &after) <= 2,
                    "adding {pages} pages at {folder} replaced {} pieces",
                    replaced(&before, &after)
                );
            }
            let gone = format!("shelf-{shelf:03}/book-{book:03}/");
            let removed: Vec<EntryPath> = paths
                .iter()
                .filter(|path| !path.as_str().starts_with(&gone))
                .cloned()
                .collect();
            let after = pieces(&removed);
            assert!(
                replaced(&before, &after) <= 2,
                "removing {gone} replaced {} pieces",
                replaced(&before, &after)
            );
        }
    }
}

/// The maximum ends a piece whatever its paths hash to, and the minimum keeps
/// a boundary from ending one early.
#[test]
fn the_minimum_and_the_maximum_force_and_suppress_a_cut() {
    let paths = library(1, 1, 50);
    let every = PiecePolicy {
        min_entries: 7,
        max_entries: 9,
        boundary_divisor: 1,
    };
    let sizes: Vec<usize> = cut(paths.iter().cloned(), |path| path, every)
        .iter()
        .map(Vec::len)
        .collect();
    assert_eq!(sizes, [7, 7, 7, 7, 7, 7, 7, 1], "every path is a boundary");
    let none = PiecePolicy {
        min_entries: 1,
        max_entries: 9,
        boundary_divisor: u64::MAX,
    };
    let sizes: Vec<usize> = cut(paths.iter().cloned(), |path| path, none)
        .iter()
        .map(Vec::len)
        .collect();
    assert_eq!(sizes, [9, 9, 9, 9, 9, 5], "no path is a boundary");
}
