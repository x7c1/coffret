use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use coffret_device::{EntryPath, FreezePreview, OpenLibrary};
use serde::Serialize;

use crate::api_error::ApiError;
use crate::entry_query::PathQuery;
use crate::finding::file_and_folder;
use crate::folder::Folder;
use crate::freeze::{freeze_folder, packs_already, Book};
use crate::state::ServerState;

use super::work::WorkDto;

/// `POST /api/freeze?path=<folder>`
///
/// Packs a folder's eligible files into Packs: every file under it, at every
/// depth, that a freeze selects — a file not yet in the Library, and one whose
/// Entry a one-file Container holds (spec: PK-1, PK-17). It is what the
/// explorer's "Pack this folder…" arms, once the person has been shown what
/// [`GET /api/freeze`](preview) counted and has said yes. Entries a Pack
/// already holds are left as they are (spec: PK-2), and a file this device
/// never placed is not this device's to pack (spec: EP-10).
///
/// A retry of a stopped drop is the same call. A drop added as a Pack arms its
/// freeze with the files it wrote as the selection, and this server keeps that
/// selection beside the run; where one is kept for the folder named, this packs
/// exactly that selection again rather than the whole folder, so a one-file
/// Entry the folder also holds is not drawn into a drop's retry (spec: PK-17).
/// Where nothing is kept it is the whole folder — and that is the one shape the
/// Library root cannot take, since a freeze narrowed to nothing would pack the
/// whole Library.
///
/// A drop's freeze refused whole because a file it selected would make a path
/// both a file and a folder (spec: EP-6) is asked for again the same way, by
/// its kept selection — together with the files under the folder that this
/// device has and no Entry stands at, outside any other drop's reservation,
/// since the file its line asks to rename stands at a path the selection never
/// named (see [`held_nowhere`]).
///
/// It takes the folder as `?path=`, the spelling every route here names a place
/// in the Library with, for the reason
/// [`PathQuery`](crate::entry_query::PathQuery) gives — the folder the work
/// answer names the run by.
///
/// A folder no mapping of this device reaches is refused before anything is
/// armed. There is nowhere under it for a local file to be (spec: EP-9), so the
/// run would walk to select nothing and commit nothing — and a `202` for work
/// that cannot happen is a browser told to follow a freeze that will never say
/// anything.
///
/// It answers with the work answer as it stands the moment the freeze is armed,
/// rather than waiting for it: the work runs in the background and the browser
/// polls for the rest of it. `202` says exactly that. A second call while one is
/// running queues the folder behind it rather than starting a second run — one
/// book at a time — and a call naming the book already running or already
/// waiting changes nothing at all.
pub async fn freeze(
    State(state): State<Arc<ServerState>>,
    Query(query): Query<PathQuery>,
) -> Result<(StatusCode, Json<WorkDto>), ApiError> {
    let book = armable(&state, query).await?;
    freeze_folder(Arc::clone(&state), book);
    Ok((StatusCode::ACCEPTED, Json(WorkDto::of(&state).await)))
}

/// `GET /api/freeze?path=<folder>`
///
/// What [`POST /api/freeze`](freeze) of the same folder would pack on this
/// device, counted before it is asked for: how many files and how many bytes,
/// at every depth under the folder — and how many it would leave out, in three
/// broad groups, so that a count smaller than the folder is not a surprise.
///
/// The count is the freeze's own scan, stopped before the first file is read
/// (see [`preview_freeze`](coffret_device::OpenLibrary::preview_freeze)), over
/// the same book the `POST` would arm — a kept selection included — so the two
/// cannot disagree about which files are selected. They can disagree only
/// where the folder or the catalog changes between the two calls.
///
/// Where any file it would pack would make a path both a file and a folder,
/// the `POST` would pack nothing at all (spec: EP-6): the answer counts those
/// files and names the first few, each with what to rename, so the explorer
/// says so before anybody asks for a run that would be refused.
///
/// It changes nothing. No Storage is reached, no key is used beyond holding the
/// Library open, nothing is written on this device, and nothing is armed. It is
/// refused exactly where the `POST` is — a folder no mapping of this device
/// reaches, and the Library root with no selection kept for it — because a
/// count of what a refused call would pack is a count of nothing
/// (spec: LA-49).
pub async fn preview(
    State(state): State<Arc<ServerState>>,
    Query(query): Query<PathQuery>,
) -> Result<Json<PreviewDto>, ApiError> {
    let book = armable(&state, query).await?;
    let preview = state
        .unlocked()?
        .preview_freeze(book.folder.listed(), book.only.as_ref())
        .await?;
    Ok(Json(PreviewDto::of(
        &book,
        &preview,
        state.freezes.running(),
        packs_already(&state.freezes, &book),
    )))
}

/// The book a freeze of the folder `query` names would pack, or the refusal
/// that keeps one from being armed.
async fn armable(state: &ServerState, query: PathQuery) -> Result<Book, ApiError> {
    // A `?path=` that is absent or empty is the Library root everywhere else on
    // these routes. A run kept for the root is a drop onto it, and its
    // selection bounds it; with nothing kept, a freeze whose prefix is nothing
    // selects every eligible Entry the mappings reach (spec: PK-17), so a
    // parameter left out would pack the whole Library — the command line's own
    // run, arrived at by omission, and one no drop can ask for. A device that
    // maps the Library root has nothing else standing between the two.
    let mut book = state.freezes.again(Folder::named(query.folder()?));
    if book.is_whole_library() {
        return Err(ApiError::bad_path(
            "it names no folder, and a freeze is of one folder rather than of the whole Library",
        ));
    }
    let library = state.unlocked()?;
    if !library.mapped(book.folder.listed()).await? {
        return Err(ApiError::no_folder_here());
    }
    // The renamed file of a refused run (spec: EP-6) is among the files that
    // no Entry stands at yet; a one-file Entry of the folder is not, and no
    // drop asked to have it packed (spec: PK-17).
    if state.freezes.refused(&book.folder) {
        if let Some(only) = book.only.as_mut() {
            let beside = held_nowhere(&library, book.folder.listed(), only).await?;
            only.extend(beside);
        }
    }
    Ok(book)
}

/// The files under `folder` that this device has and no Entry stands at, as
/// a retry of a refused freeze takes in beside its `selected` paths.
///
/// Read one folder at a time, as the listing reads them (see
/// [`added_locally`](OpenLibrary::added_locally)), and not the whole subtree:
/// the folder itself, every folder under it holding a selected path, and every
/// folder found there that the Library does not have, all of whose files are
/// ones no Entry stands at. A renamed file stands where the file it was did, so
/// it is in one of them. A file another drop's reservation names is left to
/// that drop, whose own freeze packs it with the rest of its book.
async fn held_nowhere(
    library: &OpenLibrary,
    folder: Option<&EntryPath>,
    selected: &BTreeSet<EntryPath>,
) -> Result<BTreeSet<EntryPath>, ApiError> {
    let reserved = library.reserved_paths().await?;
    let within = |path: &EntryPath| folder.is_none_or(|folder| path.is_under(folder));
    let mut to_read: Vec<Option<EntryPath>> = vec![folder.cloned()];
    for path in selected {
        let mut up = path.parent();
        while let Some(dir) = up.filter(|dir| within(dir) && Some(dir) != folder) {
            up = dir.parent();
            to_read.push(Some(dir));
        }
    }
    let mut read = BTreeSet::new();
    let mut found = BTreeSet::new();
    while let Some(dir) = to_read.pop() {
        if !read.insert(dir.clone()) {
            continue;
        }
        let added = library.added_locally(dir.as_ref()).await?;
        found.extend(
            added
                .files
                .into_iter()
                .map(|file| file.path)
                .filter(|path| selected.contains(path) || !reserved.contains(path)),
        );
        for name in added.folders {
            match EntryPath::parse(name) {
                Ok(name) => to_read.push(Some(match &dir {
                    Some(dir) => dir.below(&name),
                    None => name,
                })),
                Err(error) => tracing::debug!(%error, "a folder on disk names no Entry Path"),
            }
        }
    }
    Ok(found)
}

/// What a freeze of one folder would pack, as the explorer asks before it
/// offers the folder's Pack button.
#[derive(Debug, Serialize)]
pub struct PreviewDto {
    /// The folder the freeze would be named by.
    folder: String,
    /// How many files it would pack.
    files: usize,
    /// How many bytes those files come to on this device.
    bytes: u64,
    /// How many files under the folder a Pack already holds (spec: PK-2).
    in_pack: usize,
    /// How many Pack-held files have moved on this device since it last saw
    /// them, which a freeze leaves to `update` (spec: PK-2, PK-14).
    changed_in_pack: usize,
    /// How many Entries under the folder this device has no file of its own
    /// for (spec: EP-10).
    not_here: usize,
    /// How many paths under the folder a drop still being received, or one
    /// cut off part way, has reserved, whose files are on their way into the
    /// Library and which no freeze selects until that drop has finished
    /// receiving (spec: PK-17).
    receiving: usize,
    /// How many files an operating system keeps — `.DS_Store`, `Thumbs.db`
    /// and the like — the scan left out under the folder (spec: EP-17).
    system_files: usize,
    /// How many folders of that kind — `__MACOSX`, and at a mapped root's top
    /// a volume's own — the scan left out unentered (spec: EP-17).
    system_folders: usize,
    /// How many of the mappings the folder lies under this device cannot
    /// reach right now — at most one, for a folder — under which nothing was
    /// counted, not even as not here (spec: EP-12).
    unavailable: usize,
    /// How many of the files it would pack would each make a path both a file
    /// and a folder, so that the `POST` would pack none of them (spec: EP-6).
    file_and_folder: usize,
    /// The first of those, at most [`IN_THE_WAY_NAMED`], in Entry Path order,
    /// each with what to rename.
    in_the_way: Vec<InTheWayDto>,
    /// Whether a freeze is already running, so this one would wait its turn.
    after_current: bool,
    /// Whether this folder is being packed already, so the `POST` would arm
    /// no run of its own: the run under way packs every file this one asks
    /// for, or the folder is waiting its turn (see
    /// [`packs_already`](crate::freeze::packs_already)).
    already_packing: bool,
}

/// How many of the files that refuse a freeze its preview names.
///
/// A count says how many there are; the names are what a person renames, and a
/// handful is enough to start on. A clash with a mapped folder can stand in
/// the way of every file under it, and listing a thousand of them would bury
/// the one rename that clears them all.
pub(crate) const IN_THE_WAY_NAMED: usize = 5;

/// One file that would make a path both a file and a folder, as the preview
/// names it (spec: EP-6).
#[derive(Debug, Serialize)]
struct InTheWayDto {
    /// Where in the Library the file would stand.
    path: String,
    /// What it would make both, and what to rename — the remedy the Activity
    /// panel gives a refused run, a folder a mapping stands at never offered
    /// (spec: EP-9).
    message: String,
}

impl PreviewDto {
    fn of(
        book: &Book,
        preview: &FreezePreview,
        after_current: bool,
        already_packing: bool,
    ) -> Self {
        Self {
            folder: book.folder.as_str().to_owned(),
            files: preview.files,
            bytes: preview.bytes,
            in_pack: preview.in_pack,
            changed_in_pack: preview.changed_in_pack,
            not_here: preview.not_here,
            receiving: preview.receiving,
            system_files: preview.system_files,
            system_folders: preview.system_folders,
            unavailable: preview.unavailable.len(),
            file_and_folder: preview.file_and_folder.len(),
            in_the_way: preview
                .file_and_folder
                .iter()
                .take(IN_THE_WAY_NAMED)
                // Ending as the Activity panel's line for the refused run
                // does: the dialog that shows it offers only Close, so what
                // the person does next is ask for the Pack again.
                .map(|file| InTheWayDto {
                    path: file.path.as_str().to_owned(),
                    message: file_and_folder(
                        "adding this file would make",
                        &file.both,
                        file.mapped,
                        "pack again",
                    ),
                })
                .collect(),
            after_current,
            already_packing,
        }
    }
}
