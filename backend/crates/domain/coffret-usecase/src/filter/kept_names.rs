use std::collections::HashMap;

use coffret_model::DepositedAt;

use super::{answer, normalize_name, Books, FilterAsk, FilterRowKind, LibraryFilter, NameQuery};

/// Every Entry Path of a Library, and every book's folder, read and normalized
/// once and kept, so that a name is matched by a scan over what is kept rather
/// than by reading the catalog and normalizing every segment again
/// (spec: LA-40, LA-42).
///
/// The matching is [`filter_library`](super::filter_library)'s own — the same
/// normalization ([`normalize_name`]) and the same comparison of a query with
/// a segment ([`NameQuery::matches_normalized_segment`]) — and so is the
/// answer, row for row: only how it is computed differs.
pub struct KeptNames {
    entries: Vec<Segmented>,
    /// Every book's folder with its segments normalized, `None` for the
    /// Library root's own files: the latest deposited first, ties by folder
    /// with the root first, as [`Books::most_recent`] orders them.
    books: Vec<Option<Segmented>>,
    /// When each book was deposited, by its folder, the root as `""`.
    deposited: HashMap<Box<str>, DepositedAt>,
}

impl KeptNames {
    /// What is kept of every Entry Path, and of every book, given newest first
    /// as [`Books::most_recent`] orders them — the order
    /// [`Index::recent_books`](crate::Index::recent_books) answers in.
    pub fn of<'a>(
        paths: impl IntoIterator<Item = &'a str>,
        books: impl IntoIterator<Item = (Option<&'a str>, DepositedAt)>,
    ) -> Self {
        let mut deposited = HashMap::new();
        let books = books
            .into_iter()
            .map(|(folder, deposited_at)| {
                deposited.insert(folder.unwrap_or("").into(), deposited_at);
                folder.map(Segmented::of)
            })
            .collect();
        Self {
            entries: paths.into_iter().map(Segmented::of).collect(),
            books,
            deposited,
        }
    }

    /// What is kept of every Entry's path and deposit time, the books grouped
    /// out of them here.
    pub fn of_entries(entries: &[(&str, DepositedAt)]) -> Self {
        let books = Books::of(entries.iter().copied()).most_recent(usize::MAX, |_| true);
        Self::of(
            entries.iter().map(|(path, _)| *path),
            books
                .into_iter()
                .map(|book| (book.folder, book.deposited_at)),
        )
    }

    /// How many Entry Paths are kept.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no Entry Path is kept, which a Library holding nothing keeps.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The rows [`filter_library`](super::filter_library) keeps for `ask`, no
    /// more than `limit` of them, out of what is kept.
    pub fn filter(&self, ask: &FilterAsk, limit: usize) -> LibraryFilter {
        let rows: Vec<(&str, FilterRowKind)> = match (ask.name(), ask.recent()) {
            (name, Some(n)) => self
                .books
                .iter()
                .filter(|folder| match (name, folder) {
                    (None, _) => true,
                    // The root's own files are a book with no path, which no
                    // name stands inside.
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
            (None, None) => unreachable!("an ask names a name, a count of books, or both"),
        };
        answer(rows, limit, |folder| {
            self.deposited.get(folder.unwrap_or("")).copied()
        })
    }
}

/// The rows the n most recent books are (spec: LA-41), no more than `limit`
/// of them, out of those books alone: `books` are the n newest, in any order.
///
/// What a filter by a count alone answers without any name kept: the books are
/// the answer, and each carries its own deposit time.
pub fn recent_filter<'a>(
    books: impl IntoIterator<Item = (Option<&'a str>, DepositedAt)>,
    limit: usize,
) -> LibraryFilter {
    let books: HashMap<&str, DepositedAt> = books
        .into_iter()
        .map(|(folder, deposited_at)| (folder.unwrap_or(""), deposited_at))
        .collect();
    let rows = books
        .keys()
        .map(|folder| (*folder, FilterRowKind::Folder))
        .collect();
    answer(rows, limit, |folder| {
        books.get(folder.unwrap_or("")).copied()
    })
}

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

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::*;
    use crate::filter::{filter_library, FilterRow};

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

    fn owned() -> Vec<(&'static str, DepositedAt)> {
        ENTRIES
            .iter()
            .map(|(path, seconds)| (*path, at(*seconds)))
            .collect()
    }

    #[test]
    fn answers_as_the_full_scan_does() {
        let owned = owned();
        let kept = KeptNames::of_entries(&owned);
        assert_eq!(kept.len(), ENTRIES.len());
        let recents = [None, Some(1), Some(2), Some(5), Some(50)];
        for limit in [3, 2_000] {
            for typed in std::iter::once(None).chain(NAMES.iter().map(Some)) {
                let name = typed.map(|typed| NameQuery::new(typed).expect("a name"));
                for recent in recents.map(|n| n.and_then(NonZeroUsize::new)) {
                    let Some(ask) = FilterAsk::new(name.clone(), recent) else {
                        continue;
                    };
                    assert_eq!(
                        kept.filter(&ask, limit),
                        filter_library(&owned, &ask, limit),
                        "name {typed:?}, recent {recent:?}, limit {limit}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_recent_books_alone_answer_as_the_full_scan_does() {
        let owned = owned();
        let books = Books::of(owned.iter().copied());
        for limit in [1, 3, 2_000] {
            for n in [1, 2, 5, 50] {
                let ask = FilterAsk::new(None, NonZeroUsize::new(n)).expect("an ask");
                let newest = books.most_recent(n, |_| true);
                assert_eq!(
                    recent_filter(
                        newest.iter().map(|book| (book.folder, book.deposited_at)),
                        limit
                    ),
                    filter_library(&owned, &ask, limit),
                    "recent {n}, limit {limit}"
                );
            }
        }
    }

    #[test]
    fn a_name_and_the_recent_books_answer_rows() {
        let owned = owned();
        let kept = KeptNames::of_entries(&owned);
        let lantern = NameQuery::new("star lantern").expect("a name");
        let ask = FilterAsk::new(Some(lantern), None).expect("an ask");
        assert_eq!(
            kept.filter(&ask, 2_000).rows,
            vec![FilterRow {
                path: "Comics/ＳＴＡＲ ＬＡＮＴＥＲＮ".to_owned(),
                kind: FilterRowKind::Folder,
                deposited_at: None,
            }],
            "a series holds no file directly, so it has no deposit time"
        );
        let ask = FilterAsk::new(None, NonZeroUsize::new(2)).expect("an ask");
        let recent = kept.filter(&ask, 2_000);
        let paths: Vec<&str> = recent.rows.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(
            paths,
            ["", "Magazines/Ａ／Ｂ Review/2019/2019-01"],
            "in path order: the root's own files, and the first of the two at 500"
        );
    }
}
