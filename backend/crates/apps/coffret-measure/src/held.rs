//! The filter over names read and normalized once, and held in memory.
//!
//! The shape the server's filter may move to: rather than reading every Entry
//! of the Index and normalizing every segment of every path on each request,
//! as [`coffret_usecase::filter::filter_library`] does, read them once, keep
//! each path with its segments already normalized beside it and each book with
//! its deposit time, the books ordered newest first, and answer each query by
//! a scan over what is held. What a query then costs is that scan alone, and
//! what holding costs is [`Held::of`], once.
//!
//! The matching is the usecase's own — the same normalization
//! ([`normalize_name`]) and the same comparison of a query with a segment
//! ([`NameQuery::matches_normalized_segment`]) — and the answer is the same
//! [`LibraryFilter`], which the tests and the measurement both check against
//! `filter_library` row for row.

use std::collections::HashMap;
use std::num::NonZeroUsize;

use coffret_model::DepositedAt;
use coffret_usecase::filter::{
    normalize_name, Books, FilterRow, FilterRowKind, LibraryFilter, NameQuery,
};

/// A path with each of its segments normalized beside it.
struct Segmented {
    path: Box<str>,
    /// Every segment's normalized form, run together.
    normalized: Box<str>,
    /// For each segment in order, where its normalized form ends in
    /// `normalized` and where the segment ends in `path`, in bytes.
    ends: Box<[(u32, u32)]>,
}

impl Segmented {
    fn of(path: &str) -> Self {
        let mut normalized = String::new();
        let mut ends = Vec::new();
        let mut start = 0;
        for segment in path.split('/') {
            normalized.push_str(&normalize_name(segment));
            start += segment.len();
            ends.push((offset(normalized.len()), offset(start)));
            start += 1;
        }
        Self {
            path: path.into(),
            normalized: normalized.into(),
            ends: ends.into(),
        }
    }

    /// What [`NameQuery::shallowest_match`] answers for the path: the length
    /// of the prefix ending with the first segment the query stands inside.
    fn shallowest_match(&self, query: &NameQuery) -> Option<usize> {
        let mut from = 0;
        for &(normalized_end, path_end) in self.ends.iter() {
            let normalized_end = normalized_end as usize;
            if query.matches_normalized_segment(&self.normalized[from..normalized_end]) {
                return Some(path_end as usize);
            }
            from = normalized_end;
        }
        None
    }
}

/// A position in a path, which an Entry Path keeps far below 4 GiB.
fn offset(at: usize) -> u32 {
    u32::try_from(at).expect("an Entry Path shorter than 4 GiB")
}

/// What the filter holds of a Library.
pub struct Held {
    entries: Vec<Segmented>,
    /// Every book's folder with its segments normalized, `None` for the
    /// Library root's own files: the latest deposited first, ties by folder
    /// with the root first, as [`Books::most_recent`] orders them.
    books: Vec<Option<Segmented>>,
    /// When each book was deposited, by its folder, the root as `""`.
    deposited: HashMap<Box<str>, DepositedAt>,
}

impl Held {
    /// What is held of every Entry's path and deposit time.
    pub fn of(entries: &[(&str, DepositedAt)]) -> Self {
        // `most_recent` with every book wanted orders them all.
        let ordered = Books::of(entries.iter().copied()).most_recent(usize::MAX, |_| true);
        let deposited = ordered
            .iter()
            .map(|book| (book.folder.unwrap_or("").into(), book.deposited_at))
            .collect();
        let books = ordered
            .into_iter()
            .map(|book| book.folder.map(Segmented::of))
            .collect();
        Self {
            entries: entries
                .iter()
                .map(|(path, _)| Segmented::of(path))
                .collect(),
            books,
            deposited,
        }
    }

    /// The rows `filter_library` keeps for a name, the n most recent books,
    /// or both, no more than `limit` of them, out of what is held.
    ///
    /// `None` where it is asked for neither, which is no filter at all.
    pub fn filter(
        &self,
        name: Option<&NameQuery>,
        recent: Option<NonZeroUsize>,
        limit: usize,
    ) -> Option<LibraryFilter> {
        let mut rows: Vec<(&str, FilterRowKind)> = match (name, recent) {
            (name, Some(n)) => self
                .books
                .iter()
                .filter(|folder| match (name, folder) {
                    (None, _) => true,
                    // The root's own files are a book with no path.
                    (Some(_), None) => false,
                    (Some(name), Some(folder)) => folder.shallowest_match(name).is_some(),
                })
                .take(n.get())
                .map(|folder| {
                    (
                        folder.as_ref().map_or("", |folder| &*folder.path),
                        FilterRowKind::Folder,
                    )
                })
                .collect(),
            (Some(name), None) => self
                .entries
                .iter()
                .filter_map(|entry| {
                    entry.shallowest_match(name).map(|end| {
                        let kind = if end == entry.path.len() {
                            FilterRowKind::File
                        } else {
                            FilterRowKind::Folder
                        };
                        (&entry.path[..end], kind)
                    })
                })
                .collect(),
            (None, None) => return None,
        };
        rows.sort_unstable();
        rows.dedup();

        let total = rows.len();
        rows.truncate(limit);
        Some(LibraryFilter {
            rows: rows
                .into_iter()
                .map(|(path, kind)| FilterRow {
                    path: path.to_owned(),
                    kind,
                    deposited_at: match kind {
                        FilterRowKind::Folder => self.deposited.get(path).copied(),
                        FilterRowKind::File => None,
                    },
                })
                .collect(),
            total,
            truncated: total > limit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coffret_usecase::filter::{filter_library, FilterAsk};

    fn at(seconds: i64) -> DepositedAt {
        DepositedAt::from_unix_seconds(seconds)
    }

    /// A Library of every shape the filter tells apart: books in series,
    /// a folder holding files and folders, the root's own files, full-width
    /// and half-width names, Japanese ones, a name with `／` in it, ties in
    /// deposit time, and a match in a file's name alone.
    const ENTRIES: &[(&str, i64)] = &[
        ("Comics/ＳＴＡＲ ＬＡＮＴＥＲＮ/Vol. 01/001.jpg", 100),
        ("Comics/ＳＴＡＲ ＬＡＮＴＥＲＮ/Vol. 01/002.jpg", 400),
        ("Comics/ＳＴＡＲ ＬＡＮＴＥＲＮ/Vol. 02/001.jpg", 200),
        ("Comics/Star Lane/Vol. 01/cover.jpg", 300),
        ("Comics/Star Lane/Vol. 01/lantern.jpg", 300),
        ("Novels/中村/ｺｺﾛ/001.jpg", 250),
        ("Novels/中村/ココロ/表紙.jpg", 250),
        ("Novels/中村/notes.txt", 50),
        ("Magazines/Ａ／Ｂ Review/2019/2019-01/01.jpg", 500),
        ("Magazines/Ａ／Ｂ Review/2019/2019-02/01.jpg", 500),
        ("loose-1.jpg", 600),
        ("loose-2.jpg", 10),
        ("Vol. 99.jpg", 5),
    ];

    const NAMES: &[&str] = &[
        "vol",
        "lantern",
        "star lantern",
        "ＳＴＡＲ",
        "ココロ",
        "ｺｺﾛ",
        "表紙",
        "a/b",
        "a／b",
        "2019",
        "loose",
        "jpg",
        "no such title",
    ];

    #[test]
    fn answers_as_the_full_scan_does() {
        let owned: Vec<(&str, DepositedAt)> = ENTRIES
            .iter()
            .map(|(path, seconds)| (*path, at(*seconds)))
            .collect();
        let held = Held::of(&owned);
        let recents = [None, Some(1), Some(2), Some(5), Some(50)];
        for limit in [3, 2_000] {
            for typed in std::iter::once(None).chain(NAMES.iter().map(Some)) {
                let name = typed.map(|typed| NameQuery::new(typed).expect("a name"));
                for recent in recents.map(|n| n.and_then(NonZeroUsize::new)) {
                    let Some(ask) = FilterAsk::new(name.clone(), recent) else {
                        assert_eq!(held.filter(name.as_ref(), recent, limit), None);
                        continue;
                    };
                    assert_eq!(
                        held.filter(name.as_ref(), recent, limit),
                        Some(filter_library(&owned, &ask, limit)),
                        "name {typed:?}, recent {recent:?}, limit {limit}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_name_and_the_recent_books_answer_rows() {
        let owned: Vec<(&str, DepositedAt)> = ENTRIES
            .iter()
            .map(|(path, seconds)| (*path, at(*seconds)))
            .collect();
        let held = Held::of(&owned);
        let lantern = NameQuery::new("star lantern").expect("a name");
        let rows = held
            .filter(Some(&lantern), None, 2_000)
            .expect("a filter")
            .rows;
        assert_eq!(
            rows,
            vec![FilterRow {
                path: "Comics/ＳＴＡＲ ＬＡＮＴＥＲＮ".to_owned(),
                kind: FilterRowKind::Folder,
                deposited_at: None,
            }],
            "a series holds no file directly, so it has no deposit time"
        );
        let recent = held
            .filter(None, NonZeroUsize::new(2), 2_000)
            .expect("a filter");
        let paths: Vec<&str> = recent.rows.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(
            paths,
            ["", "Magazines/Ａ／Ｂ Review/2019/2019-01"],
            "in path order: the root's own files, and the first of the two at 500"
        );
    }
}
