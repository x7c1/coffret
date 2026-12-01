//! The synced Library: about a hundred and fifty thousand small files, each
//! its own Container.
//!
//! What `--scenario large-containers` writes, and what
//! `make large-seed LARGE_FILES=150000` (scripts/large.sh) carries into a
//! Library of its own. The other large Libraries freeze their books into
//! Packs, so they hold a few thousand Containers however many files; this one
//! is synced, a Container a file, so that its Keyring — one element a
//! Container — is the size a Library of that many Containers has, which is
//! what the commit's Keyring transfer is measured against.
//!
//! The shape is a person's photos: a top-level folder a year, a folder a
//! month in it, and albums in the months. Every photo is a tiny JPEG, since
//! what is measured is the Keyring and the Index rather than the content, each
//! drawn from its own position in the sequence. The years are listed on
//! standard output, one per line, in the order they are to be mapped and
//! synced: a sync a year, so that the Library is committed in a run of large
//! commits rather than in one.

use crate::large::PAGE_SIZE;
use crate::{photo, save_jpeg, Lcg};
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::path::Path;

/// How many files the Library holds.
pub const FILES: usize = 150_000;

/// The years, each a top-level folder.
const YEARS: std::ops::RangeInclusive<u32> = 2010..=2024;

/// How many photos an album holds at least, and at most.
const ALBUM: std::ops::RangeInclusive<usize> = 40..=240;

const PLACES: &[&str] = &[
    "Harbor",
    "Garden",
    "Station",
    "Coast",
    "Mountains",
    "Market",
    "Festival",
    "Museum",
    "River",
    "Snow",
    "Park",
    "Lake",
    "Old town",
    "海辺",
    "花火",
    "紅葉",
    "雪まつり",
];

/// One album: a folder of photos, by file name.
#[derive(Clone, Debug)]
pub struct Album {
    /// The folder, relative to the output, `/`-separated.
    pub folder: String,
    pub photos: Vec<String>,
}

/// Everything the synced Library holds.
#[derive(Clone, Debug, Default)]
pub struct Synced {
    pub albums: Vec<Album>,
    /// The top-level folders, one `coffret map` and `coffret sync` each, in
    /// the order they are to be synced.
    pub sync_units: Vec<String>,
}

impl Synced {
    /// How many files there are.
    pub fn files(&self) -> usize {
        self.albums.iter().map(|album| album.photos.len()).sum()
    }
}

/// The synced Library, described: exactly [`FILES`] photos, the same share in
/// every year, and as evenly over a year's months as they divide.
pub fn layout() -> Synced {
    let mut synced = Synced::default();
    let mut rng = Lcg::new(FILES);
    let yearly = FILES / YEARS.count();
    let mut numbered = 0usize;
    for year in YEARS {
        let top = format!("Photos {year}");
        for month in 1..=12 {
            let mut left = yearly / 12 + usize::from(month <= yearly % 12);
            let mut album = 0;
            while left > 0 {
                album += 1;
                let drawn = ALBUM.start() + rng.next() as usize % (ALBUM.end() - ALBUM.start() + 1);
                // The month's last album takes what is left rather than leave
                // one too small to be an album.
                let count = if left - drawn.min(left) < *ALBUM.start() {
                    left
                } else {
                    drawn
                };
                let place = PLACES[rng.next() as usize % PLACES.len()];
                let photos = (0..count)
                    .map(|_| {
                        numbered += 1;
                        format!("IMG_{numbered:06}.jpg")
                    })
                    .collect();
                synced.albums.push(Album {
                    folder: format!("{top}/{year}-{month:02}/{album:02} {place}"),
                    photos,
                });
                left -= count;
            }
        }
        synced.sync_units.push(top);
    }
    synced
}

/// Writes `synced` under `out`.
pub fn write(out: &Path, synced: &Synced) -> Result<()> {
    for album in &synced.albums {
        let folder = out.join(&album.folder);
        std::fs::create_dir_all(&folder)
            .with_context(|| format!("cannot create {}", folder.display()))?;
    }
    let jobs: Vec<(std::path::PathBuf, usize)> = synced
        .albums
        .iter()
        .flat_map(|album| {
            album
                .photos
                .iter()
                .map(move |name| out.join(&album.folder).join(name))
        })
        .enumerate()
        .map(|(index, path)| (path, index))
        .collect();
    jobs.par_iter()
        .try_for_each(|(path, index)| save_jpeg(path, photo(*index, PAGE_SIZE)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_years_share_the_files_evenly() {
        assert_eq!(FILES % YEARS.count(), 0);
    }

    #[test]
    fn holds_a_hundred_and_fifty_thousand_files_a_container_each() {
        let synced = layout();
        assert_eq!(synced.files(), FILES);
        let mut names = HashSet::new();
        for album in &synced.albums {
            for photo in &album.photos {
                assert!(
                    names.insert(format!("{}/{photo}", album.folder)),
                    "{}/{photo} is one file",
                    album.folder
                );
            }
        }
    }

    #[test]
    fn is_the_same_on_every_run() {
        let (one, two) = (layout(), layout());
        assert_eq!(one.sync_units, two.sync_units);
        assert!(one
            .albums
            .iter()
            .zip(&two.albums)
            .all(|(a, b)| a.folder == b.folder && a.photos == b.photos));
    }

    #[test]
    fn syncs_every_album_once_a_year_at_a_time() {
        let synced = layout();
        assert_eq!(synced.sync_units.len(), YEARS.count());
        for album in &synced.albums {
            let units = synced
                .sync_units
                .iter()
                .filter(|unit| album.folder.starts_with(&format!("{unit}/")))
                .count();
            assert_eq!(units, 1, "{} is synced once", album.folder);
        }
        for unit in &synced.sync_units {
            let files: usize = synced
                .albums
                .iter()
                .filter(|album| album.folder.starts_with(&format!("{unit}/")))
                .map(|album| album.photos.len())
                .sum();
            assert_eq!(files, FILES / YEARS.count(), "{unit} is one year's share");
        }
    }

    #[test]
    fn every_album_is_an_album() {
        for album in layout().albums {
            assert!(
                album.photos.len() >= *ALBUM.start(),
                "{} holds {} photos",
                album.folder,
                album.photos.len()
            );
        }
    }

    #[test]
    fn writes_every_photo_as_a_jpeg() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let synced = Synced {
            albums: vec![Album {
                folder: "Photos 2010/2010-01/01 海辺".to_owned(),
                photos: vec!["IMG_000001.jpg".to_owned(), "IMG_000002.jpg".to_owned()],
            }],
            sync_units: Vec::new(),
        };
        write(dir.path(), &synced).expect("written");
        let folder = dir.path().join("Photos 2010/2010-01/01 海辺");
        let first = folder.join("IMG_000001.jpg");
        let image = image::open(&first).expect("a JPEG");
        assert_eq!(
            (image.width(), image.height()),
            (PAGE_SIZE.width, PAGE_SIZE.height)
        );
        assert_ne!(
            std::fs::read(&first).expect("read"),
            std::fs::read(folder.join("IMG_000002.jpg")).expect("read"),
            "no photo is a copy of another"
        );
    }
}
