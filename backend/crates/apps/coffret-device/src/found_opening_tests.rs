//! What an open found of the committed Keyring, met by a write run.
//!
//! A write run examines the committed Keyring before it commits and repairs
//! it (spec: KL-11), so what the open's catch-up found of the set may be
//! mended by the time the run ends. Each write run drops the open's finding,
//! and the catch-up after it says only what its own read finds (spec: KL-15).

use std::collections::BTreeSet;
use std::sync::Arc;

use coffret_model::{Generation, LibraryId, MasterKey, MasterKeyEpoch};
use coffret_usecase::commit::ShortKeyring;
use coffret_usecase::delete::DeleteSelection;
use coffret_usecase::{InMemoryIndex, InMemoryStore, LibraryKeys, UNWATCHED};

use crate::open_library::{FoundOpening, OpenLibrary};
use crate::testing::{entry_path, local_fs};

/// What the open's catch-up found: a position of the set established as lost.
fn short() -> ShortKeyring {
    ShortKeyring::new(Generation::FIRST, 3, 1, 0)
}

/// A device over an empty Library, whose open found the set [`short`].
///
/// The Library is empty, so the catch-up after a run reads no Keyring and
/// finds nothing of its own: whatever it says of the set is the open's.
fn device(spool: &std::path::Path) -> OpenLibrary {
    OpenLibrary {
        store: Arc::new(InMemoryStore::new(64)),
        index: Arc::new(InMemoryIndex::new()),
        local_fs: local_fs(),
        trash: local_fs(),
        keys: LibraryKeys::derive(
            &MasterKey::from_bytes([0x5a; MasterKey::BYTE_LEN]),
            MasterKeyEpoch::FIRST,
        ),
        spool: spool.join("spool"),
        parcel_dir: spool.join("parcels"),
        parcel_len: coffret_format::PARCEL_LEN,
        library_id: LibraryId::from_bytes([0x11; LibraryId::BYTE_LEN]),
        name: None,
        epoch: MasterKeyEpoch::FIRST,
        provider: "s3",
        grant: None,
        births: Default::default(),
        fetch_memory: Default::default(),
        filter_memory: Default::default(),
        live: Default::default(),
        found_opening: FoundOpening::new(Some(short())),
    }
}

/// What the catch-up after a run says of the set.
async fn said_after(library: &OpenLibrary) -> Option<ShortKeyring> {
    library
        .catch_up()
        .await
        .expect("an empty Library catches up")
        .short
}

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().expect("a temporary directory must be available")
}

// KL-15: the case the others are told apart from: with no write run between,
// the first catch-up says what the open found, once.
#[tokio::test]
async fn the_first_catch_up_says_what_the_open_found() {
    let dir = scratch();
    let library = device(dir.path());
    assert_eq!(said_after(&library).await, Some(short()));
    assert_eq!(said_after(&library).await, None);
}

// KL-15: a sync reads the set itself, so the open's finding goes unsaid.
#[tokio::test]
async fn a_sync_leaves_the_open_finding_unsaid() {
    let dir = scratch();
    let library = device(dir.path());
    let _ = library.sync(&UNWATCHED).await;
    assert_eq!(said_after(&library).await, None);
}

// KL-15: a rename reads the set itself, so the open's finding goes unsaid.
#[tokio::test]
async fn a_rename_leaves_the_open_finding_unsaid() {
    let dir = scratch();
    let library = device(dir.path());
    let _ = library
        .rename(entry_path("albums"), entry_path("photos"), &UNWATCHED)
        .await;
    assert_eq!(said_after(&library).await, None);
}

// KL-15: a delete reads the set itself, so the open's finding goes unsaid.
#[tokio::test]
async fn a_delete_leaves_the_open_finding_unsaid() {
    let dir = scratch();
    let library = device(dir.path());
    let selection = DeleteSelection {
        paths: BTreeSet::from([entry_path("albums/spring.jpg")]),
        folders: BTreeSet::new(),
    };
    let _ = library.delete(selection, &UNWATCHED).await;
    assert_eq!(said_after(&library).await, None);
}

// KL-15: a freeze reads the set itself, so the open's finding goes unsaid.
#[tokio::test]
async fn a_freeze_leaves_the_open_finding_unsaid() {
    let dir = scratch();
    let library = device(dir.path());
    let _ = library.freeze(None, None, 1 << 20, &UNWATCHED).await;
    assert_eq!(said_after(&library).await, None);
}

// KL-15: a repack reads the set itself, so the open's finding goes unsaid.
#[tokio::test]
async fn a_repack_leaves_the_open_finding_unsaid() {
    let dir = scratch();
    let library = device(dir.path());
    let _ = library.repack(None, 1 << 20, &UNWATCHED).await;
    assert_eq!(said_after(&library).await, None);
}
