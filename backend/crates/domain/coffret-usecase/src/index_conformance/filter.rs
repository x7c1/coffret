//! The filter over what the Index answers, against the filter over every Entry.
//!
//! A server answers a filter from names it read once and kept, and from the
//! books the Index keeps newest first (spec: LA-40, LA-41, LA-42). Both are
//! copies of the catalog, and a copy can go stale: these cases hold the
//! answers to [`filter_library`] over every Entry the Index holds, and hold
//! the copy to being made again once the catalog has changed.

use std::num::NonZeroUsize;

use coffret_model::{ContainerAddition, ContainerKind, DepositedAt};

use crate::filter::{filter_library, FilterAsk, FilterMemory, LibraryFilter, NameQuery};
use crate::index::Index;
use crate::index_conformance::fixtures::{addition, container_id, record};
use crate::index_conformance::index_under_test::IndexUnderTest;
use crate::index_conformance::renames::{rename, renaming};

/// `addition(seed, kind, …)` over the paths of `files`, each deposited at the
/// second beside it.
fn deposited(seed: u8, kind: ContainerKind, files: &[(&str, i64)]) -> ContainerAddition {
    let paths: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
    let (container, entries, _) = addition(seed, kind, &paths).into_parts();
    ContainerAddition::new(
        container,
        entries,
        files
            .iter()
            .map(|(_, seconds)| DepositedAt::from_unix_seconds(*seconds))
            .collect(),
    )
    .expect("a fixture's deposit times are one for each of its Entries")
}

/// What [`filter_library`] answers over every Entry `index` holds.
async fn scanned(index: &dyn Index, ask: &FilterAsk, limit: usize) -> LibraryFilter {
    let entries = index
        .entries_under(None)
        .await
        .expect("reading every Entry must succeed");
    let paths: Vec<(&str, DepositedAt)> = entries
        .iter()
        .map(|location| (location.path().as_str(), location.deposited_at))
        .collect();
    filter_library(&paths, ask, limit)
}

fn ask(name: Option<&str>, recent: Option<usize>) -> FilterAsk {
    FilterAsk::new(
        name.map(|typed| NameQuery::new(typed).expect("a name")),
        recent.map(|n| NonZeroUsize::new(n).expect("a positive count")),
    )
    .expect("a name, a count, or both")
}

/// LA-40, LA-41, LA-42: over books in several folders and at the root, some
/// deposited in the same second, a filter by a name, by a count of books and
/// by both answers what the filter over every Entry answers, row for row, at
/// every count and limit — asked of one memory one after another, so the
/// names kept and the answer remembered are what answer most of them.
pub async fn the_filter_answers_as_the_full_scan_does(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .apply(record(
            0,
            vec![
                deposited(
                    1,
                    ContainerKind::Pack,
                    &[
                        ("Comics/Star Lantern/Vol. 01/001.jpg", 100),
                        ("Comics/Star Lantern/Vol. 01/002.jpg", 400),
                        ("Comics/Star Lantern/Vol. 02/001.jpg", 200),
                        ("Comics/Star Lane/Vol. 01/lantern.jpg", 400),
                        ("Novels/Author/notes.txt", 50),
                        ("Novels/Author/Lantern Tales/001.jpg", 400),
                    ],
                ),
                deposited(
                    2,
                    ContainerKind::Pack,
                    &[
                        ("loose-1.jpg", 400),
                        ("loose-2.jpg", 10),
                        ("Vol. 99.jpg", 5),
                    ],
                ),
                deposited(
                    3,
                    ContainerKind::OneFile,
                    &[("Albums/2026/spring.jpg", 300)],
                ),
            ],
            vec![],
        ))
        .await
        .expect("applying the record must succeed");

    let memory = FilterMemory::default();
    let names = [
        None,
        Some("vol"),
        Some("lantern"),
        Some("star"),
        Some("2026"),
        Some("loose"),
        Some("jpg"),
        Some("no such title"),
    ];
    for limit in [1, 3, 2_000] {
        for name in names {
            for recent in [None, Some(1), Some(2), Some(3), Some(50)] {
                if name.is_none() && recent.is_none() {
                    continue;
                }
                let ask = ask(name, recent);
                for _ in 0..2 {
                    assert_eq!(
                        memory
                            .filter(index, &ask, limit)
                            .await
                            .expect("filtering must succeed"),
                        scanned(index, &ask, limit).await,
                        "name {name:?}, recent {recent:?}, limit {limit}",
                    );
                }
            }
        }
    }
    assert_eq!(
        memory.builds(),
        1,
        "the names are read and normalized once while the catalog stands still"
    );
}

/// The names kept and the answer remembered are made again once the catalog
/// changes — an Entry added, renamed or removed — and not before: the same
/// ask over an unchanged catalog is answered with the answer before, and a
/// count of books alone reads no names at all.
pub async fn the_filter_keeps_its_names_until_the_catalog_changes(fixture: &IndexUnderTest) {
    let index = fixture.index();
    index
        .apply(record(
            0,
            vec![deposited(
                1,
                ContainerKind::Pack,
                &[("Star/001.jpg", 100), ("Moon/001.jpg", 200)],
            )],
            vec![],
        ))
        .await
        .expect("applying the record must succeed");

    let memory = FilterMemory::default();
    let star = ask(Some("star"), None);
    let answered = |filter: LibraryFilter| -> Vec<String> {
        filter.rows.into_iter().map(|row| row.path).collect()
    };
    let filter = |ask: FilterAsk| {
        let memory = &memory;
        async move {
            memory
                .filter(index, &ask, 2_000)
                .await
                .expect("filtering must succeed")
        }
    };

    assert_eq!(answered(filter(star.clone()).await), ["Star"]);
    assert_eq!((memory.builds(), memory.scans()), (1, 1));
    assert_eq!(answered(filter(star.clone()).await), ["Star"]);
    assert_eq!(
        (memory.builds(), memory.scans()),
        (1, 1),
        "the same ask over an unchanged catalog is the answer remembered"
    );
    assert_eq!(answered(filter(ask(Some("moon"), None)).await), ["Moon"]);
    assert_eq!(
        (memory.builds(), memory.scans()),
        (1, 2),
        "another ask is a scan over the names kept"
    );
    assert_eq!(answered(filter(ask(None, Some(1))).await), ["Moon"]);
    assert_eq!(
        (memory.builds(), memory.scans()),
        (1, 3),
        "a count alone reads the books, and no names"
    );

    index
        .apply(record(
            1,
            vec![deposited(
                2,
                ContainerKind::OneFile,
                &[("Starlight/001.jpg", 300)],
            )],
            vec![],
        ))
        .await
        .expect("applying an addition must succeed");
    assert_eq!(answered(filter(star.clone()).await), ["Star", "Starlight"]);
    assert_eq!(memory.builds(), 2, "an addition makes the names again");

    index
        .apply(renaming(
            record(2, vec![], vec![]),
            vec![rename(1, 1, "Stardust/001.jpg")],
        ))
        .await
        .expect("applying a rename must succeed");
    assert_eq!(
        answered(filter(star.clone()).await),
        ["Star", "Stardust", "Starlight"]
    );
    assert_eq!(memory.builds(), 3, "a rename makes the names again");
    assert_eq!(
        answered(filter(ask(None, Some(1))).await),
        ["Starlight"],
        "and the books are read again"
    );

    index
        .apply(record(3, vec![], vec![container_id(2)]))
        .await
        .expect("applying a removal must succeed");
    assert_eq!(answered(filter(star).await), ["Star", "Stardust"]);
    assert_eq!(memory.builds(), 4, "a removal makes the names again");
}
