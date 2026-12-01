//! Adding a dropped file to a mapped folder, and the fence around where it
//! may land — together with the reading of that folder which has to keep the
//! same fence, since a name coffret reserves is no more a local file to list
//! than it is a place to write.
//!
//! Nothing here reaches Storage: adding a file writes to a folder and to
//! nothing else, so the cases hand the device an empty catalog with one mapping
//! and read the folder back afterwards.
//!
//! What they are mostly about is the shape of the disk under that mapping. An
//! Entry Path comes from whichever device committed it and says nothing about
//! this one, so a component that is an ordinary folder there may be a symbolic
//! link here — out of the mapped root, or back inside it. A writer that followed
//! one would put somebody's upload where the mappings never pointed, which is
//! what EP-4 and EP-11 exist to refuse. Every case about a link, or about a file
//! standing where a folder must be, therefore asserts twice: what the upload did
//! with the path, *and* that what the upload must not touch is exactly as it
//! was.

use std::path::PathBuf;
use std::sync::Arc;

use coffret_model::{LibraryId, MasterKey, MasterKeyEpoch, Mtime};
use coffret_usecase::device_state::Mapping;
use coffret_usecase::fetch::FetchError;
use coffret_usecase::root_marker;
use coffret_usecase::{InMemoryIndex, InMemoryStore, Index, LibraryKeys};
use tempfile::TempDir;

use crate::error::Error;
use crate::open_library::OpenLibrary;
use crate::testing::{entry_path, every_link, local_fs, register_root};

/// What a case drops onto the device.
const DROPPED: &[u8] = b"what somebody dropped onto a folder";

/// What stands outside the mapped root, which no upload may touch.
const OUTSIDE: &[u8] = b"a file of the person's own, outside the Library";

/// What stands inside it where a folder would have to go, which no upload may
/// touch either.
const IN_THE_WAY: &[u8] = b"a file of the person's own, where a folder would go";

/// A device with one Library-root mapping onto an empty folder, and somewhere
/// outside that folder to keep what no upload may reach.
///
/// Both live under one temporary directory that travels with the fixture, so a
/// case that panics leaves nothing behind — and so that the folder outside the
/// mapped root is this case's own rather than a name two cases running at once
/// would share.
struct Device {
    library: OpenLibrary,
    /// The mapped root, which is what the Library's paths stand under.
    root: PathBuf,
    /// A folder beside it, which no Entry Path names.
    elsewhere: PathBuf,
    // Dropped last, removing both.
    _held: TempDir,
}

async fn device() -> Device {
    device_mapped_at(None).await
}

/// The same device, with its one mapping standing for the Library folder
/// `prefix` rather than the Library root (spec: EP-9).
async fn device_mapped_at(prefix: Option<&str>) -> Device {
    let held = TempDir::new().expect("a temporary directory must be available");
    let root = held.path().join("mapped");
    let elsewhere = held.path().join("elsewhere");
    for folder in [&root, &elsewhere] {
        std::fs::create_dir_all(folder).expect("making a case's folder must succeed");
    }

    // Registered, because nothing is placed into a root whose marker does not
    // agree with what its mapping records (spec: EP-13) — and every case here is
    // about an upload that reaches the folder.
    let expected = register_root(&root);
    let index = InMemoryIndex::new();
    index
        .set_mapping(Mapping::new(prefix.map(entry_path), root.clone()).expecting(expected))
        .await
        .expect("recording a mapping must succeed");

    let library = OpenLibrary {
        store: Arc::new(InMemoryStore::new(64)),
        index: Arc::new(index),
        local_fs: local_fs(),
        trash: local_fs(),
        keys: LibraryKeys::derive(
            &MasterKey::from_bytes([0x5a; MasterKey::BYTE_LEN]),
            MasterKeyEpoch::FIRST,
        ),
        spool: std::env::temp_dir(),
        parcel_dir: std::env::temp_dir().join("parcels"),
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
        found_opening: Default::default(),
    };
    Device {
        library,
        root,
        elsewhere,
        _held: held,
    }
}

impl Device {
    /// A folder outside the mapped root holding one file of the person's own.
    fn secrets(&self) -> PathBuf {
        let secrets = self.elsewhere.join("secrets");
        std::fs::create_dir_all(&secrets).expect("making a folder must succeed");
        std::fs::write(secrets.join("authorized_keys"), OUTSIDE)
            .expect("writing a file must succeed");
        secrets
    }
}

/// Adds one file, and says what happened.
async fn drop_file(library: &OpenLibrary, path: &str) -> Result<(), Error> {
    let mut incoming = library.add_file(&entry_path(path)).await?;
    incoming.write(DROPPED).await?;
    incoming.keep(None).await
}

/// The Entry Path a refusal names, which every case here expects to be its own.
///
/// The blocked folder travels beside it and is what the message names; what
/// these cases are about is that the upload was refused at all, so it is passed
/// over here.
fn refused_path(error: Error) -> String {
    match error {
        Error::FileNotAdded { cause } => match *cause {
            FetchError::UnmaterializablePath { path, .. } => path.as_str().to_owned(),
            other => panic!("the upload must be refused as unmaterializable, and was {other:?}"),
        },
        other => panic!("the upload must be refused as unmaterializable, and was {other:?}"),
    }
}

/// The Entry Path and the reserved component a refusal names.
///
/// Beside [`refused_path`] rather than folded into it, because the two verdicts
/// are answered differently and the difference is the point: a path no local
/// name can stand for names the folder a descent stopped at, and a path carrying
/// a name coffret keeps names the component itself — which is the one part of it
/// a person can change (spec: EP-4).
fn refused_reserved(error: Error) -> (String, String) {
    match error {
        Error::FileNotAdded { cause } => match *cause {
            FetchError::ReservedComponent { path, component } => {
                (path.as_str().to_owned(), component)
            }
            other => panic!("the upload must be refused as reserved, and was {other:?}"),
        },
        other => panic!("the upload must be refused as reserved, and was {other:?}"),
    }
}

/// The Entry Path and the trash folder a refusal about a desktop's trash names.
///
/// Beside [`refused_reserved`] rather than folded into it, for the reason
/// [`refused_folded`] is: the trash is the desktop's and not a name coffret
/// keeps, so which verdict was raised is what decides the sentence
/// (spec: EP-16).
fn refused_trash(error: Error) -> (String, String) {
    match error {
        Error::FileNotAdded { cause } => match *cause {
            FetchError::TrashFolderComponent { path, component } => {
                (path.as_str().to_owned(), component)
            }
            other => panic!("the upload must be refused as into the trash, and was {other:?}"),
        },
        other => panic!("the upload must be refused as into the trash, and was {other:?}"),
    }
}

/// The Entry Path and the component a refusal about a *folded* spelling names.
///
/// Beside [`refused_reserved`] and not folded into it, because which of the two
/// verdicts was raised is exactly what these cases are about: the sentence
/// [`refused_reserved`] stands for calls the name coffret's own and says a scan
/// steps over it, and neither is true of a folder somebody named `.COFFRET`
/// (spec: EP-14). A helper that took either would let the two swap places
/// without a test noticing.
fn refused_folded(error: Error) -> (String, String) {
    match error {
        Error::FileNotAdded { cause } => match *cause {
            FetchError::FoldedReservedComponent { path, component } => {
                (path.as_str().to_owned(), component)
            }
            other => {
                panic!("a folded spelling must be refused as its own verdict, and was {other:?}")
            }
        },
        other => panic!("a folded spelling must be refused as its own verdict, and was {other:?}"),
    }
}

/// The same, where a *read* met the folded spelling rather than a drop.
///
/// The verdict is the same one and what wraps it is not. A drop that is turned
/// away is [`Error::FileNotAdded`] — a file was handed over and not added
/// — and a read has no file in hand to say that of, so it answers as
/// [`Error::LocalFilesNotRead`]: what did not happen is that somebody was shown
/// what is in a folder of theirs. Held apart from [`refused_folded`] rather than
/// made to take either, so that a call site swapping one of the two for the
/// other cannot pass unnoticed.
fn read_refused_folded(error: Error) -> (String, String) {
    let refused = |other: &dyn std::fmt::Debug| -> ! {
        panic!("a read of a folded spelling must be refused as its own verdict, and was {other:?}")
    };
    match error {
        Error::LocalFilesNotRead { cause } => match *cause {
            FetchError::FoldedReservedComponent { path, component } => {
                (path.as_str().to_owned(), component)
            }
            other => refused(&other),
        },
        other => refused(&other),
    }
}

/// What a person reads over a drop that was turned away does not begin by
/// naming a fetch.
///
/// The verdicts inside the chain are the fetch's vocabulary, that being where
/// the rules about where a file may stand on this device are written once
/// (spec: EP-4, EP-9). The sentence on the outside is not: nothing was fetched
/// and nobody asked for one, and what the person did was hand over a file.
///
/// Both construction sites are asserted, because they are different ones — the
/// reservation this call raises itself, and the descent's verdict built back in
/// the error type — and the crate has a conversion from that vocabulary
/// standing ready that makes `Error::Fetch`. A `?` or an `into()` slipped into
/// either would move this sentence with nothing else changing.
#[tokio::test]
async fn a_refused_drop_does_not_begin_by_naming_a_fetch() {
    let device = device().await;

    let reserved = drop_file(&device.library, ".coffret/root")
        .await
        .expect_err("an upload into the management area must be refused");
    assert_eq!(reserved.to_string(), "the file was not added");
    assert!(
        every_link(&reserved).contains(".coffret"),
        "the chain still names the component there is anything to do about, and read {}",
        every_link(&reserved),
    );

    std::fs::write(device.root.join("albums"), IN_THE_WAY).expect("writing a file must succeed");
    let blocked = drop_file(&device.library, "albums/spring.jpg")
        .await
        .expect_err("an upload under an ordinary file must be refused");
    assert_eq!(blocked.to_string(), "the file was not added");
}

/// And what a person reads over a folder of their own that could not be read.
///
/// The same rule from the other side, and it is a third sentence rather than
/// either of the other two: nothing was fetched, and nothing was handed over
/// to be added — somebody opened a folder and was not shown what is in it.
///
/// Every raiser a case can reach is walked: the single-path form, and both of
/// the listing's — the path of the folder that was asked about, and a name
/// standing inside it. The conversion that makes `Error::Fetch` is still there
/// for a `?` or an `into()` to pick up at any one of them, and the reach of this
/// refusal is narrow enough — a folder named so that it folds to the management
/// area — that nothing else would notice.
///
/// Two raisers on this side are not among them, and no case here can be: each
/// wraps what the translation reported, and the only thing the translation
/// reports that is not already answered with nothing is a catalog that could not
/// be read — which is `Error::Index` whichever conversion carries it, and is
/// pinned as that by the crate's cases over a catalog that refuses. A `?` put
/// back at either of those two would change nothing a caller sees today, and
/// would leave every test standing.
#[tokio::test]
async fn a_refused_read_does_not_begin_by_naming_a_fetch() {
    const NOT_READ: &str = "what this device has of its own there was not read";
    let device = device().await;

    let Err(one) = device.library.added_at(&entry_path(".COFFRET/root")).await else {
        panic!("a folded spelling must be refused rather than answered with nothing");
    };
    assert_eq!(one.to_string(), NOT_READ);
    assert!(
        every_link(&one).contains(".COFFRET"),
        "the chain still names the folder there is anything to do about, and read {}",
        every_link(&one),
    );

    let asked = device
        .library
        .added_locally(Some(&entry_path(".COFFRET")))
        .await
        .expect_err("a folded spelling must be refused rather than listed as empty");
    assert_eq!(asked.to_string(), NOT_READ);

    let albums = device.root.join("albums");
    std::fs::create_dir_all(albums.join(".COFFRET")).expect("making a folder must succeed");
    let nested = device
        .library
        .added_locally(Some(&entry_path("albums")))
        .await
        .expect_err("a folded spelling in a listing must be refused");
    assert_eq!(nested.to_string(), NOT_READ);
}

/// A folder above the file that is a symbolic link out of the mapped root is
/// refused, and what it points at is untouched.
///
/// The shape is the one another device makes without meaning anything by it:
/// `link/authorized_keys` is an ordinary folder and a file over there, and here
/// `link` happens to be a symbolic link to a folder of the person's own. Writing
/// through it would replace a file the Library has never held and never will,
/// which is exactly the content EP-11 keeps a write from destroying.
#[tokio::test]
async fn a_parent_symlink_out_of_the_root_is_refused() {
    let device = device().await;
    let secrets = device.secrets();
    std::os::unix::fs::symlink(&secrets, device.root.join("link"))
        .expect("making a symbolic link must succeed");

    let refused = drop_file(&device.library, "link/authorized_keys")
        .await
        .expect_err("an upload through a symbolic link must be refused");
    assert_eq!(refused_path(refused), "link/authorized_keys");

    assert_eq!(
        std::fs::read(secrets.join("authorized_keys")).expect("the file outside is still there"),
        OUTSIDE,
        "byte for byte as it was: nothing may be written through the link",
    );
}

/// The same refusal where the link is deeper in the chain rather than first.
///
/// The fence is every component and not the first one: a mapped root whose
/// `albums/` is an ordinary folder and whose `albums/2026` is a link out is the
/// same escape one level down, and a check that only looked at the top-level
/// name would walk straight past it.
#[tokio::test]
async fn a_symlink_deeper_in_the_chain_is_refused() {
    let device = device().await;
    let secrets = device.secrets();
    std::fs::create_dir_all(device.root.join("albums")).expect("making a folder must succeed");
    std::os::unix::fs::symlink(&secrets, device.root.join("albums").join("2026"))
        .expect("making a symbolic link must succeed");

    let refused = drop_file(&device.library, "albums/2026/authorized_keys")
        .await
        .expect_err("an upload through a symbolic link must be refused");
    assert_eq!(refused_path(refused), "albums/2026/authorized_keys");

    assert_eq!(
        std::fs::read(secrets.join("authorized_keys")).expect("the file outside is still there"),
        OUTSIDE,
        "byte for byte as it was, however deep the link was",
    );
}

/// A link pointing back *inside* the mapped root is refused too.
///
/// Nothing escapes here, and it is still not the place the mappings name. EP-9
/// gives an Entry Path one local path on this device, and a file written through
/// a second name for that folder is not at it. A scan walking the root would
/// find the file under its real name and offer it to the Library at a path
/// nobody asked for. Refused rather than quietly redirected, on the
/// no-silent-selection posture EP-4 sets.
#[tokio::test]
async fn a_symlink_pointing_inside_the_root_is_refused() {
    let device = device().await;
    std::fs::create_dir_all(device.root.join("albums")).expect("making a folder must succeed");
    std::os::unix::fs::symlink("albums", device.root.join("pictures"))
        .expect("making a symbolic link must succeed");

    let refused = drop_file(&device.library, "pictures/spring.jpg")
        .await
        .expect_err("an upload through a symbolic link must be refused");
    assert_eq!(refused_path(refused), "pictures/spring.jpg");

    assert!(
        !device.root.join("albums").join("spring.jpg").exists(),
        "the folder the link points at is untouched",
    );
}

/// The file's own name being a symbolic link out of the root does not carry the
/// upload out of it.
///
/// The last component is the one the folders above it are not, and the fence
/// there is the rename rather than the descent: a rename replaces the *name* in
/// the folder the descent left open rather than following what that name points
/// at, so the link is what goes and the person's file on the other side of it is
/// untouched. The upload itself is allowed, because replacing what stands at the
/// path is what adding a file to a mapped folder means once the caller has
/// decided it may be written (spec: EP-11).
#[tokio::test]
async fn a_symlink_at_the_files_own_name_is_replaced_rather_than_followed() {
    let device = device().await;
    let secrets = device.secrets();
    std::os::unix::fs::symlink(
        secrets.join("authorized_keys"),
        device.root.join("authorized_keys"),
    )
    .expect("making a symbolic link must succeed");

    drop_file(&device.library, "authorized_keys")
        .await
        .expect("the upload lands on the name, whatever that name held");

    assert_eq!(
        std::fs::read(secrets.join("authorized_keys")).expect("the file outside is still there"),
        OUTSIDE,
        "byte for byte as it was: nothing may be written through the link",
    );

    let placed = device.root.join("authorized_keys");
    assert!(
        placed
            .symlink_metadata()
            .expect("something stands at the name")
            .is_file(),
        "the name holds the file that was dropped, rather than the link it held",
    );
    assert_eq!(
        std::fs::read(&placed).expect("the file must be readable"),
        DROPPED,
    );
}

/// A component that is an ordinary file rather than a folder is refused the same
/// way a symbolic link is.
///
/// `O_DIRECTORY` is the other half of what each step of the descent asks for,
/// and what it answers is a verdict EP-4 already has: no file on this device can
/// stand for the path, a name on the way to it being occupied by something that
/// is not a folder. Reported as that rather than as whatever the operating
/// system said about creating a directory — and the file in the way is left
/// exactly as it is.
#[tokio::test]
async fn an_ordinary_file_where_a_folder_must_be_is_refused() {
    let device = device().await;
    std::fs::write(device.root.join("albums"), IN_THE_WAY).expect("writing a file must succeed");

    let refused = drop_file(&device.library, "albums/spring.jpg")
        .await
        .expect_err("an upload under an ordinary file must be refused");
    assert_eq!(refused_path(refused), "albums/spring.jpg");

    assert_eq!(
        std::fs::read(device.root.join("albums")).expect("the file is still there"),
        IN_THE_WAY,
        "the file that stood where a folder had to go is untouched",
    );
}

/// The ordinary case is unchanged: real folders all the way down, and the file
/// lands where the mappings say.
///
/// Including the folders that were not there yet — an Entry Path's separators
/// are the whole of what a folder is, so the descent makes them (spec: EP-2).
#[tokio::test]
async fn an_ordinary_chain_of_folders_takes_the_file() {
    let device = device().await;

    drop_file(&device.library, "albums/2026/spring.jpg")
        .await
        .expect("an upload into real folders must succeed");

    let placed = device.root.join("albums").join("2026").join("spring.jpg");
    assert_eq!(
        std::fs::read(&placed).expect("the file must be where the mappings say"),
        DROPPED,
    );
}

// EP-11, FM-9: a dropped file is stamped with the time it was handed over with
// before it appears, so what stands at the final path carries the person's
// file's time — a moment before 1970 included — and not the moment it was
// written.
#[tokio::test]
async fn a_dropped_file_carries_the_time_it_was_handed_over_with() {
    let device = device().await;

    let mut incoming = device
        .library
        .add_file(&entry_path("old.jpg"))
        .await
        .expect("an upload into the mapped root must succeed");
    incoming
        .write(DROPPED)
        .await
        .expect("the bytes are written");
    incoming
        .keep(Some(Mtime::from_unix_seconds(-86_401)))
        .await
        .expect("the file is kept");

    let modified = std::fs::metadata(device.root.join("old.jpg"))
        .expect("the file is where the mappings say")
        .modified()
        .expect("this platform keeps a modification time");
    assert_eq!(
        Some(modified),
        Mtime::from_unix_seconds(-86_401).to_system_time()
    );
}

/// A drop under the device's own management area is refused, and nothing is
/// written.
///
/// `.coffret` inside a mapped folder is coffret's, at any depth: a scan never
/// enters it and never reports anything under it (spec: EP-14), so a file taken
/// in there would sit in the person's own folder, visible, and permanently
/// outside the Library. And the folder holds the marker the root's identity is
/// read from, so a drop at that name would take the identity away from the
/// mapping that recorded it (spec: EP-13).
///
/// Refused on the name before the mappings are read, which is why the case can
/// assert that the marker `register_root` planted is byte for byte as it was:
/// nothing reached the disk at all.
#[tokio::test]
async fn a_dropped_file_under_the_management_area_is_refused() {
    let device = device().await;
    let marker = device
        .root
        .join(root_marker::MANAGEMENT_AREA)
        .join(root_marker::MARKER_FILE);
    let registered = std::fs::read(&marker).expect("the mapped root was registered");

    let refused = drop_file(&device.library, ".coffret/root")
        .await
        .expect_err("an upload into the management area must be refused");
    assert_eq!(
        refused_reserved(refused),
        (".coffret/root".to_owned(), ".coffret".to_owned()),
    );

    assert_eq!(
        std::fs::read(&marker).expect("the marker is still there"),
        registered,
        "the root's own identity is untouched",
    );

    // And at any depth, which is where a check reading only the first component
    // would walk straight past it.
    let deeper = drop_file(&device.library, "albums/.coffret/root")
        .await
        .expect_err("the reservation holds however deep the name is");
    assert_eq!(
        refused_reserved(deeper),
        ("albums/.coffret/root".to_owned(), ".coffret".to_owned()),
    );
    assert!(
        !device.root.join("albums").exists(),
        "nothing was made on the way to a name that was never going to be written",
    );
}

/// A drop under coffret's scratch prefix is refused the same way.
///
/// The other half of one reservation. The prefix is what a scan steps over so
/// that a half-written scratch never becomes an Entry, whichever local writer
/// left one (spec: EP-11) — an upload into a mapped folder as much as a fetch.
/// That makes a file added under it exactly as invisible to the Library as
/// one under the management area — and just as silently so, were it accepted.
#[tokio::test]
async fn a_dropped_file_under_the_scratch_prefix_is_refused() {
    let device = device().await;

    let refused = drop_file(&device.library, ".coffret-fetch-abc.part")
        .await
        .expect_err("an upload at a scratch name must be refused");
    assert_eq!(
        refused_reserved(refused),
        (
            ".coffret-fetch-abc.part".to_owned(),
            ".coffret-fetch-abc.part".to_owned(),
        ),
    );

    let deeper = drop_file(&device.library, "albums/.coffret-fetch-abc/spring.jpg")
        .await
        .expect_err("the reservation holds however deep the name is");
    assert_eq!(
        refused_reserved(deeper),
        (
            "albums/.coffret-fetch-abc/spring.jpg".to_owned(),
            ".coffret-fetch-abc".to_owned(),
        ),
    );
    assert!(
        !device.root.join("albums").exists(),
        "nothing was made on the way to a name that was never going to be written",
    );
    assert_eq!(
        std::fs::read_dir(&device.root)
            .expect("the mapped root can be read")
            .count(),
        1,
        "and the folder holds what it held: the management area and nothing else",
    );
}

/// A folder a desktop keeps its trash in at the top of the mapped root is
/// neither listed nor dropped into, and the refusal is one of its own rather
/// than the one coffret's reserved names get (spec: EP-16).
///
/// A scan never enters such a folder, so a file dropped there would sit in the
/// mapped folder and never be carried in, and a folder named in the listing
/// would offer a place nothing in it belongs to. Only at the top of the root:
/// the same name deeper down is the person's own folder.
#[tokio::test]
async fn a_desktop_trash_folder_at_the_top_of_the_root_is_kept_out() {
    let device = device().await;
    std::fs::create_dir_all(device.root.join(".Trash").join("files"))
        .expect("making a folder must succeed");
    std::fs::write(device.root.join(".Trash").join("spring.jpg"), DROPPED)
        .expect("writing a file must succeed");
    std::fs::create_dir_all(device.root.join("albums").join(".Trash"))
        .expect("making a folder must succeed");

    let listed = device
        .library
        .added_locally(None)
        .await
        .expect("reading the mapped root must succeed");
    assert_eq!(
        listed.folders,
        ["albums"],
        "the trash folder at the top of the root is not named",
    );
    let inside = device
        .library
        .added_locally(Some(&entry_path(".Trash")))
        .await
        .expect("a trash folder is an empty answer and not a refusal");
    assert!(
        inside.is_empty(),
        "nothing in the trash is an addition: {inside:?}"
    );
    let deeper = device
        .library
        .added_locally(Some(&entry_path("albums")))
        .await
        .expect("reading a mapped folder must succeed");
    assert_eq!(
        deeper.folders,
        [".Trash"],
        "the same name deeper down is the person's"
    );

    let refused = drop_file(&device.library, ".Trash/x.jpg")
        .await
        .expect_err("an upload into a trash folder must be refused");
    assert_eq!(
        refused_trash(refused),
        (".Trash/x.jpg".to_owned(), ".Trash".to_owned()),
    );
    assert!(
        !device.root.join(".Trash").join("x.jpg").exists(),
        "nothing was written into the trash",
    );
    drop_file(&device.library, "albums/.Trash/x.jpg")
        .await
        .expect("a folder of that name deeper down takes a drop");
}

/// A name an operating system keeps beside the person's files is neither listed
/// nor opened as a local file, nor dropped at, and the refusal is one of its own
/// (spec: EP-17). A volume's own folder is left out at the root's top alone.
#[tokio::test]
async fn a_name_the_operating_system_keeps_is_kept_out() {
    let device = device().await;
    for relative in [
        ".DS_Store",
        "page.jpg",
        "albums/._page.jpg",
        "albums/Thumbs.db",
        ".Spotlight-V100/index",
        "__MACOSX/._page.jpg",
        "albums/.Spotlight-V100/kept.txt",
    ] {
        let at = device.root.join(relative);
        std::fs::create_dir_all(at.parent().expect("a case writes below a folder"))
            .expect("making a folder must succeed");
        std::fs::write(at, DROPPED).expect("writing a file must succeed");
    }

    let listed = device
        .library
        .added_locally(None)
        .await
        .expect("reading the mapped root must succeed");
    let names: Vec<&str> = listed.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["page.jpg"]);
    assert_eq!(listed.folders, ["albums"]);
    let deeper = device
        .library
        .added_locally(Some(&entry_path("albums")))
        .await
        .expect("reading a mapped folder must succeed");
    assert!(deeper.files.is_empty(), "{deeper:?}");
    assert_eq!(deeper.folders, [".Spotlight-V100"]);
    let inside = device
        .library
        .added_locally(Some(&entry_path("__MACOSX")))
        .await
        .expect("a folder the system keeps is an empty answer and not a refusal");
    assert!(inside.is_empty(), "{inside:?}");
    assert!(device
        .library
        .added_at(&entry_path("albums/Thumbs.db"))
        .await
        .expect("asking about a local file must succeed")
        .is_none());

    let refused = drop_file(&device.library, "albums/.DS_Store")
        .await
        .expect_err("a drop at a name the system keeps must be refused");
    match refused {
        Error::FileNotAdded { cause } => match *cause {
            FetchError::SystemFileComponent { path, component } => {
                assert_eq!(path.as_str(), "albums/.DS_Store");
                assert_eq!(component, ".DS_Store");
            }
            other => panic!("the drop must be refused as a system file, and was {other:?}"),
        },
        other => panic!("the drop must be refused as a system file, and was {other:?}"),
    }
    drop_file(&device.library, "albums/.Spotlight-V100/x.jpg")
        .await
        .expect("a volume's folder name deeper down takes a drop");
}

/// A file standing in a desktop's trash folder at the top of the mapped root is
/// not opened as a local file, which is what the listing beside it already says
/// of the folder; the same name deeper down is the person's (spec: EP-16).
#[tokio::test]
async fn a_file_in_a_desktop_trash_folder_is_not_opened_as_a_local_file() {
    let device = device().await;
    std::fs::create_dir_all(device.root.join(".Trash")).expect("making a folder must succeed");
    std::fs::write(device.root.join(".Trash").join("x.jpg"), DROPPED)
        .expect("writing a file must succeed");
    std::fs::create_dir_all(device.root.join("albums").join(".Trash"))
        .expect("making a folder must succeed");
    std::fs::write(
        device.root.join("albums").join(".Trash").join("x.jpg"),
        DROPPED,
    )
    .expect("writing a file must succeed");

    let read = device
        .library
        .added_at(&entry_path(".Trash/x.jpg"))
        .await
        .expect("a file in the trash is an empty answer and not a refusal");
    assert!(
        read.is_none(),
        "nothing in the trash is a local file, and one of {} bytes was answered",
        read.map_or(0, |file| file.len()),
    );
    let deeper = device
        .library
        .added_at(&entry_path("albums/.Trash/x.jpg"))
        .await
        .expect("reading a local file must succeed");
    assert!(
        deeper.is_some(),
        "the same name deeper down is the person's"
    );
}

/// Under a mapping that stands for a Library folder, the trash folder that is
/// kept out of a read is the first component under the *root* (spec: EP-9,
/// EP-16).
#[tokio::test]
async fn under_a_mapping_prefix_a_file_in_the_trash_folder_is_not_opened() {
    let device = device_mapped_at(Some("lib")).await;
    std::fs::create_dir_all(device.root.join(".Trashes")).expect("making a folder must succeed");
    std::fs::write(device.root.join(".Trashes").join("x.jpg"), DROPPED)
        .expect("writing a file must succeed");

    let read = device
        .library
        .added_at(&entry_path("lib/.Trashes/x.jpg"))
        .await
        .expect("a file in the trash is an empty answer and not a refusal");
    assert!(read.is_none());
}

/// Under a mapping that stands for a Library folder, the trash folder is still
/// the first component under the *root*: the prefix is no folder on this disk
/// (spec: EP-9, EP-16).
#[tokio::test]
async fn under_a_mapping_prefix_the_trash_folder_is_the_first_component_under_the_root() {
    let device = device_mapped_at(Some("lib")).await;
    std::fs::create_dir_all(device.root.join(".Trashes")).expect("making a folder must succeed");
    std::fs::create_dir_all(device.root.join("albums")).expect("making a folder must succeed");

    let listed = device
        .library
        .added_locally(Some(&entry_path("lib")))
        .await
        .expect("reading the mapped root must succeed");
    assert_eq!(listed.folders, ["albums"]);

    let refused = drop_file(&device.library, "lib/.Trashes/x.jpg")
        .await
        .expect_err("an upload into a trash folder must be refused");
    assert_eq!(
        refused_trash(refused),
        ("lib/.Trashes/x.jpg".to_owned(), ".Trashes".to_owned()),
    );
    assert!(!device.root.join(".Trashes").join("x.jpg").exists());
}

/// Nothing under the device's own management area is listed as a local file.
///
/// The reading side of the same fence the drop cases are about. `added_locally`
/// reads a mapped folder as it stands rather than asking the catalog, so it is
/// the one answer about local files that could report coffret's own marker as
/// something of the person's waiting to be backed up — and EP-14 says nothing
/// under the reserved name is a file to back up. Asserted in the three shapes
/// the reservation takes here: the folder itself, the name standing inside an
/// ordinary mapped folder, and one file under it asked for by path.
///
/// All three are the *exact* spelling, which EP-14 prices and passes over in
/// silence. That silence is what the case below is contrasted against, so it is
/// held here rather than assumed: a check that asked the fold first would turn
/// every one of these into a refusal about coffret's own folder.
#[tokio::test]
async fn nothing_under_the_management_area_is_listed_as_a_local_file() {
    let device = device().await;
    let marker = device
        .root
        .join(root_marker::MANAGEMENT_AREA)
        .join(root_marker::MARKER_FILE);
    let registered = std::fs::read(&marker).expect("the mapped root was registered");

    let inside = device
        .library
        .added_locally(Some(&entry_path(root_marker::MANAGEMENT_AREA)))
        .await
        .expect("a reserved folder is an empty answer and not a refusal");
    assert!(
        inside.is_empty(),
        "the device's own marker is no local file of anybody's: {inside:?}",
    );

    // An ordinary *file* at the reserved name, which the kind check below the
    // name would let through: the reservation is the name, whatever stands at it.
    let albums = device.root.join("albums");
    std::fs::create_dir_all(&albums).expect("making a folder must succeed");
    std::fs::write(albums.join(root_marker::MANAGEMENT_AREA), DROPPED)
        .expect("writing a file must succeed");
    std::fs::write(albums.join("spring.jpg"), DROPPED).expect("writing a file must succeed");

    let listed = device
        .library
        .added_locally(Some(&entry_path("albums")))
        .await
        .expect("reading a mapped folder must succeed");
    let names: Vec<&str> = listed.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(
        names,
        ["spring.jpg"],
        "the person's own file is reported and the reserved name is not",
    );

    // Reading one file at the reserved name, which is the answer the folded
    // spelling below is deliberately *not* given. The marker really is on disk
    // at this path, so `None` here is the reservation answering and not the
    // file's absence — and it is what the file route reads before it falls
    // through to a fetch.
    let read = device
        .library
        .added_at(&entry_path(format!(
            "{}/{}",
            root_marker::MANAGEMENT_AREA,
            root_marker::MARKER_FILE
        )))
        .await
        .expect("the reserved name is an empty answer here and not a refusal");
    assert!(
        read.is_none(),
        "coffret's own marker is no local file of anybody's, and one of {} bytes was answered",
        read.map_or(0, |file| file.len()),
    );

    assert_eq!(
        std::fs::read(&marker).expect("the marker is still there"),
        registered,
        "and reading a folder wrote nothing into it",
    );
}

/// A folder standing in a mapped folder is named, and only the ones that are
/// somebody's.
///
/// A volume kept as chapter folders has no file of its own one level down, so
/// the files alone would say the place is empty — and a freeze into it would
/// take every chapter. The folders are what say otherwise. The same names are
/// left out as for a file: coffret's scratch, the management area, and a
/// symbolic link, which is nothing this device may offer the Library whatever
/// it points at (spec: EP-8, EP-14).
#[tokio::test]
async fn the_folders_standing_in_a_mapped_folder_are_named() {
    let device = device().await;
    let volume = device.root.join("volume");
    std::fs::create_dir_all(volume.join("chapter-2")).expect("making a folder must succeed");
    std::fs::create_dir_all(volume.join("chapter-1")).expect("making a folder must succeed");
    std::fs::write(volume.join("chapter-1").join("page.jpg"), DROPPED)
        .expect("writing a file must succeed");
    std::fs::create_dir_all(volume.join(root_marker::MANAGEMENT_AREA))
        .expect("making a folder must succeed");
    std::fs::create_dir_all(volume.join(coffret_usecase::scratch::incoming_name().as_str()))
        .expect("making a folder must succeed");
    std::os::unix::fs::symlink(device.secrets(), volume.join("elsewhere"))
        .expect("making a symbolic link must succeed");

    let listed = device
        .library
        .added_locally(Some(&entry_path("volume")))
        .await
        .expect("reading a mapped folder must succeed");
    assert_eq!(listed.files, [], "no file stands in the folder itself");
    assert_eq!(
        listed.folders,
        ["chapter-1", "chapter-2"],
        "the person's folders are named, in EP-3 order, and nothing else is",
    );
}

/// A name that folds to the reserved one is refused everywhere the reservation
/// is asked, and never quietly passed over.
///
/// EP-14 compares the name with ASCII case folded, and the two verdicts that
/// draws are not the same one. The exact spelling is coffret's own folder and
/// is stepped over in silence, which is the single cost the rule prices. A
/// spelling that only folds to it is the person's folder on every volume that
/// does not fold, and on one that does there is no telling which it is — so
/// each of these sites says so instead. Passing them over as well would take
/// any of 128 folders out of a backup on the strength of a cost stated for one
/// name, and the person would learn of it when they needed the files back.
///
/// The sites here are the three ways a path or a name reaches a mapped folder
/// from this layer: adding a file, reading one file, and reading a folder.
/// Each names the component, which is the one part of it a person can change.
///
/// And each raises the verdict kept for a folded spelling rather than the one
/// about a name coffret keeps for itself, which is what [`refused_folded`] holds
/// them to: that other sentence calls the name coffret's own and says a scan
/// steps over it, and about `.COFFRET` neither is true.
#[tokio::test]
async fn a_case_variant_of_the_reserved_name_is_refused_rather_than_skipped() {
    let device = device().await;
    let marker = device
        .root
        .join(root_marker::MANAGEMENT_AREA)
        .join(root_marker::MARKER_FILE);
    let registered = std::fs::read(&marker).expect("the mapped root was registered");

    let refused = drop_file(&device.library, "albums/.COFFRET/spring.jpg")
        .await
        .expect_err("a drop under a folded spelling must be refused");
    assert_eq!(
        refused_folded(refused),
        (
            "albums/.COFFRET/spring.jpg".to_owned(),
            ".COFFRET".to_owned(),
        ),
    );
    assert!(
        !device.root.join("albums").exists(),
        "and nothing was made on the way to a name that was never going to be written",
    );

    // Reading one file. `None` is what the exact name answers here, and it is
    // the one answer this may not give: it reads as "no file of yours stands
    // there" about a folder that may well be theirs.
    let Err(refused) = device.library.added_at(&entry_path(".COFFRET/root")).await else {
        panic!("a folded spelling must be refused rather than answered with nothing");
    };
    assert_eq!(
        read_refused_folded(refused),
        (".COFFRET/root".to_owned(), ".COFFRET".to_owned()),
    );

    // Reading the folder itself, where the exact name is an empty answer.
    let refused = device
        .library
        .added_locally(Some(&entry_path(".COFFRET")))
        .await
        .expect_err("a folded spelling must be refused rather than listed as empty");
    assert_eq!(
        read_refused_folded(refused),
        (".COFFRET".to_owned(), ".COFFRET".to_owned()),
    );

    // And the name standing inside an ordinary mapped folder, where the exact
    // name is a row left out of the listing. A row left out is a row nobody
    // knows to ask about, so the listing is refused whole.
    let albums = device.root.join("albums");
    std::fs::create_dir_all(albums.join(".COFFRET")).expect("making a folder must succeed");
    std::fs::write(albums.join("spring.jpg"), DROPPED).expect("writing a file must succeed");

    let refused = device
        .library
        .added_locally(Some(&entry_path("albums")))
        .await
        .expect_err("a folded spelling in a listing must be refused");
    assert_eq!(
        read_refused_folded(refused),
        ("albums/.COFFRET".to_owned(), ".COFFRET".to_owned()),
    );

    assert_eq!(
        std::fs::read(&marker).expect("the marker is still there"),
        registered,
        "and none of the four refusals wrote anything into the root",
    );
}
