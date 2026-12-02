use std::io;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{header, HeaderValue};
use axum::response::Response;
use coffret_device::{
    EntryFetch, EntryFetchOutcome, EntryPath, EntryState, Error, FetchError, LocalFile,
    OpenLibrary, Redacted,
};
use futures_util::{stream, TryStreamExt};
use serde::Deserialize;
use tracing::{info, warn};

use crate::activity_log::Ended;
use crate::api_error::ApiError;
use crate::classify::classify;
use crate::entry_query::PathQuery;
use crate::fill::fill_folder;
use crate::folder::Folder;
use crate::refresh::when_stale::fetch_caught_up_if_stale;
use crate::reported::Reported;
use crate::state::ServerState;

/// The two ways of asking the file route that sit beside `?path=`: `?peek=`
/// and `?fill=`.
///
/// A query of its own rather than fields of [`PathQuery`], which every route
/// naming one path reads: these are ways of asking this route alone. Both are
/// read out of the one query string, and each ignores the other's parameters.
#[derive(Debug, Deserialize)]
pub struct ReadQuery {
    /// Whether the bytes are wanted only where they are on this device already.
    #[serde(default)]
    peek: bool,
    /// Whether answering arms the fill of the file's folder, as reading a page
    /// does; `false` is a read ahead of the reader (spec: LA-33).
    #[serde(default = "arms_a_fill")]
    fill: bool,
}

/// What a request that does not say arms: a fill, since a page opened is the
/// signal the rest of its folder is wanted.
fn arms_a_fill() -> bool {
    true
}

/// `GET /api/file?path=<entry>[&peek=true | &fill=false]`
///
/// The Entry's plaintext, from the folder this device maps it into. Present here
/// already, and the file at its translated local path is it (spec: EP-9, EP-10);
/// not present, and the fetch that places it runs first (spec: EP-11). Either
/// way what the browser gets is a file on this device rather than anything
/// passed through from Storage: no ciphertext, no key, and no token crosses this
/// route.
///
/// Three places the bytes may come from, in the order they are asked for: the
/// file this device placed for a current Entry, a file somebody added that no
/// sync has carried in yet, and a fetch. The first two are files already on this
/// device; the third is the only one that reaches Storage.
///
/// With `peek=true` the route answers from this device alone and sets nothing
/// going: only the first two are asked, and where neither has the file it is
/// refused as not here ([`ApiError::not_on_this_device`]) rather than fetched.
/// Nor does a peek arm
/// the fill a page answered from disk otherwise arms (see
/// `fill_unless_whole`). It is what the explorer's details pane asks for to
/// draw a preview of the focused row: walking the focus down a list is not
/// opening anything, and a preview that fetched from Storage, or set the rest
/// of a folder coming, would turn a glance at a row into a download.
///
/// With `fill=false` the route reads as it otherwise does — from disk where
/// the file is here, and through a fetch from Storage where it is not — and
/// arms no fill, of either kind (spec: LA-33). It is what the explorer asks
/// for to read ahead of a reader: the first pages of the folder the reader is
/// about to step into, and the cover of a folder the reader's sheet or the
/// details pane is on, where this device does not have it. A fill of a
/// second folder supersedes the one running, so reading ahead into the next
/// folder the ordinary way would stop the fill of the folder still being
/// read. What its fetch found goes into the work answer's own `findings`
/// (see [`ReadFindings`](crate::ReadFindings)), there being no fill to carry
/// it. Once the reader steps into the folder its pages are read the ordinary
/// way, and that arms the fill there.
///
/// Served whole. A range request is not honoured, because nothing asks for one —
/// a browser's `<img>` sends none — and honouring one would mean a second way of
/// reading an Entry with a second set of answers about a fetch that has to
/// happen first.
///
/// Whole is not the same as at once. The file is handed to the response as an
/// open reader and goes out as it is read, so what this route costs in memory is
/// one buffer whatever the Entry is — and the Library puts no ceiling on what an
/// Entry may be (spec: PK-3). Reading it into a `Vec` first would have made the
/// server's memory a function of somebody's largest scan, on the one route whose
/// product exists to store such things.
///
/// A request that is not a peek and is refused is logged among the server's
/// finished work, and one answered settles the refusals logged before it for
/// the same file (spec: LA-12): a page that was not looking when its reader
/// met Storage gone can read it back, and a reader that has the page now is
/// not told it failed. A peek is nobody opening anything, and is logged
/// neither way. A read ahead answered settles them as a read does — the file
/// is here now, and a failure left standing beside it would tell its reader
/// otherwise — but its refusal is not logged: it is the explorer guessing what
/// will be opened next, and the refusal is met again, and said, when the file
/// is.
pub async fn file(
    State(state): State<Arc<ServerState>>,
    Query(query): Query<PathQuery>,
    read: Query<ReadQuery>,
) -> Result<Response, ApiError> {
    let asked = (!read.peek).then(|| query.entry().ok()).flatten();
    let opened = read.fill;
    let answered = answer(Arc::clone(&state), query, read).await;
    if let Some(path) = asked {
        logged(&state, &path, &answered, opened);
    }
    answered
}

/// Logs what one reader's request came to: a refusal only where it was
/// `opened`, read the ordinary way rather than ahead.
///
/// Not every refusal is a failure of the fetch. A locked Library is a state
/// the explorer already says, once, with the unlock beside it — logged, it
/// would be one more line for every page the reader asked for while locked.
/// And an Entry that is not in the catalog is the reader holding a row the
/// Library no longer has, which the listing it asks for next answers.
fn logged(
    state: &ServerState,
    path: &EntryPath,
    answered: &Result<Response, ApiError>,
    opened: bool,
) {
    match answered {
        Ok(_) => state.activity.fetched(path.as_str()),
        Err(refusal) if opened && !matches!(refusal.kind(), "locked" | "no_such_entry") => {
            state.activity.record(Ended::Fetch {
                path: path.as_str().to_owned(),
                refusal: Reported::of(refusal),
            });
        }
        Err(_) => {}
    }
}

/// The file itself, or what refused it.
async fn answer(
    state: Arc<ServerState>,
    query: PathQuery,
    Query(ReadQuery { peek, fill }): Query<ReadQuery>,
) -> Result<Response, ApiError> {
    // A peek arms nothing whatever it says of a fill: it sets nothing going.
    let arms = fill && !peek;
    // The keys, once, for the whole of this: the three places the bytes may come
    // from are one question about one Entry, and a lock that landed between two
    // of them would be a request answered out of half an answer (spec: DK-2).
    //
    // They are given up where this returns, and the bytes go out after that. That
    // is not a hole: what is left by then is an open handle on a plaintext file
    // of this device's own, which no key of the Library opens and no lock closes.
    // Every decision that needed one — whether the Entry is current, where it
    // stands, whether to fetch it — was made while this was held.
    let library = state.unlocked()?;
    let path = query.entry()?;

    if library.state_of(&path).await? == EntryState::Present {
        match library.open_local_file(&path).await {
            Ok(Some(file)) => {
                if arms {
                    fill_unless_whole(&state, &library, &path).await?;
                }
                return Ok(served(&path, file, "present"));
            }
            // The row says this device placed the file and the file is not
            // there now. That is a finding rather than a failure, and the fetch
            // below is what states it — as `LocallyChanged`, a pending local
            // change the sync flow owns rather than a file to put back
            // (spec: EP-10, EP-11).
            Ok(None) => {}
            // The row survived the Entry: another device removed the Container
            // the Entry lived in, and this device's file stays in the folder to
            // be reported rather than silently left behind (spec: EP-10). There
            // is no current Entry to translate, so nothing here can answer — but
            // the file is standing in the mapped folder, which is what the
            // listing is already showing it as, and what the next branch reads.
            Err(ref refusal) if row_outlived_its_entry(refusal) => {}
            Err(cause) => return Err(cause.into()),
        }
    }

    // A file somebody added that no sync has carried in yet: it is in the mapped
    // folder, it is theirs, and the listing is already showing it. Reading it is
    // reading their own file — there is no Entry to fetch and nothing to be
    // declined about, and a reader that would not open it until a sync had run
    // would be refusing to show somebody what they had just put there.
    if let Some(file) = library.added_at(&path).await? {
        return Ok(served(&path, file, "added"));
    }

    // Everything past here reaches Storage, which a peek never does.
    if peek {
        return Err(ApiError::not_on_this_device());
    }

    // Answered the moment the Entry is on disk, while the rest of the parcel it
    // came out of is still arriving (spec: PK-16). What that rest finds of kept
    // parcels not held goes to whichever fill takes it in — or, for a read
    // ahead, which arms none, to the work answer's own findings (spec: LA-33).
    //
    // A stale catalog is caught up once and the Entry asked for again, which is
    // the one catch-up a fetch here ever makes.
    let fetched = fetch_caught_up_if_stale(&state, || {
        state.fetches.fetch(library.shared(), path.clone(), {
            let state = Arc::clone(&state);
            move |unheld| {
                if arms {
                    state.fills.hear_unheld(unheld);
                } else {
                    state.read_findings.hear(None, unheld);
                }
            }
        })
    })
    .await??;
    answered_by(&state, &path, arms, fetched)?;
    // Both answers that reach here say the file was on this device a moment ago:
    // one was just renamed onto its name, and the other was opened to be
    // answered at all. So nothing there is left for this to be a verdict about,
    // and what it covers is the window between that moment and this call —
    // somebody removing the file out of the mapped folder in between. A server
    // refusal is the honest reading of that: the request was answerable when it
    // was decided, and the state it was decided on is gone.
    let file = library.open_local_file(&path).await?.ok_or_else(|| {
        ApiError::unreadable(io::Error::new(
            io::ErrorKind::NotFound,
            "the fetched file is no longer present",
        ))
    })?;
    Ok(served(&path, file, "fetched"))
}

/// What a fetch the file route asked for came to, short of the file itself:
/// a fill armed, findings heard, or the refusal of a declined Entry.
fn answered_by(
    state: &Arc<ServerState>,
    path: &EntryPath,
    arms: bool,
    fetched: EntryFetchOutcome,
) -> Result<(), ApiError> {
    match fetched.fetch {
        // This device did not have the file and does now, which says something
        // about the folder around it: whoever opened this one is going to open
        // its neighbours. So the rest of the folder is brought over in the
        // background from here, because fetching is implicit and there is no
        // button that asks for it. A fetch having been necessary is one way
        // the folder shows it is not wholly here; a page that was here already
        // in a folder that is not is the other (see `fill_unless_whole`).
        //
        // A file is what this answers with, so what the fetch read of the
        // committed Keyring on the way, and the kept parcels it found not held
        // and read again, go with the fill it arms: that fill never fetches
        // this Entry again, and its line is where a person who only opens
        // files hears of them (spec: KL-15, PK-21).
        //
        // A read ahead arms nothing, so no fill's line is there to say what
        // its fetch found: the work answer says it in its own findings
        // instead, where it is said whether or not a fill ever follows
        // (spec: LA-33).
        EntryFetch::Placed if arms => fill_folder(
            Arc::clone(state),
            Folder::holding(path),
            fetched.short,
            fetched.unheld,
        ),
        EntryFetch::Placed => state.read_findings.hear(fetched.short, fetched.unheld),
        // The file was placed by the time the fetch looked, and nothing is
        // armed. Where another caller's fetch placed it while this one waited
        // its turn, nothing was read and nothing is carried. Where the run
        // itself found it placed, what it carries of the Keyring — the open's
        // finding among it, where this is the first fetch since the open
        // (spec: KL-15) — is said in the work answer's findings, as a read
        // ahead's is (spec: LA-33): taken by this run, it would be said by
        // nobody else.
        EntryFetch::AlreadyPresent => state.read_findings.hear(fetched.short, fetched.unheld),
        // A declined Entry arms nothing, and its refusal keeps the one shape
        // every declined Entry is answered with, saying only why it was
        // declined. What its fetch carries of the Keyring is said in the work
        // answer's findings, as for a file already present.
        EntryFetch::Surfaced(surfaced) => {
            state.read_findings.hear(fetched.short, fetched.unheld);
            return Err(ApiError::declined(&surfaced));
        }
        // A reader's request is never cancelled: it is asked through `fetch`,
        // which hands the run nothing that could stop it (spec: PK-21).
        EntryFetch::Cancelled => {
            unreachable!("a file request's fetch is asked with no cancellation")
        }
    }
    Ok(())
}

/// Arms the fill of the folder holding `path` where some Entry in it is not on
/// this device and no fill has ended on it yet, for a page that was answered
/// from disk.
///
/// A page opened in a folder that is not wholly here is the signal, whether or
/// not that page had to be fetched. Two books sharing a Pack is the case that
/// needs this half of it: the second book's first page is often placed out of
/// the parcel the first book's last page was read from, so opening that book
/// fetches nothing — and a fill armed only by a fetch would leave the reader
/// waiting at the first page that is not here (spec: PK-16).
///
/// Not on every page turned, though: a folder a run has ended on arms nothing
/// here, for the reason [`Fills::has_ended`](crate::fill::Fills::has_ended)
/// gives (spec: EP-11).
///
/// The same fill a placement arms, with nothing to carry: no fetch ran, so
/// nothing of the Keyring was read and no kept parcel was found unheld. A
/// folder whose own files are all here, the common case, arms nothing; the
/// catalog is asked only where no fill has ended on the folder, and then
/// only whether one of its Entries is not here (spec: LA-48).
async fn fill_unless_whole(
    state: &Arc<ServerState>,
    library: &OpenLibrary,
    path: &EntryPath,
) -> Result<(), ApiError> {
    let folder = Folder::holding(path);
    if state.fills.has_ended(&folder) {
        return Ok(());
    }
    if !library.directly_present(folder.listed()).await? {
        fill_folder(Arc::clone(state), folder, None, Vec::new());
    }
    Ok(())
}

/// Whether a refusal to open the placed file is the row having outlived the
/// Entry it was written for.
///
/// Named, because the branch above turns on it and nothing in the type system
/// keeps the two in step: the device layer chooses which of its refusals carries
/// the fetch's vocabulary for this reading, and a pattern here that stopped
/// matching would go on compiling — with the case falling through to the arm
/// below it and a row this device is meant to report becoming a failure instead.
/// So the pattern is written once and the case below holds it against the value
/// the call really makes.
fn row_outlived_its_entry(refusal: &Error) -> bool {
    matches!(
        refusal,
        Error::LocalFileNotOpened { cause }
            if matches!(**cause, FetchError::EntryNotCurrent { .. }),
    )
}

/// The plaintext, as what the classifier says it is.
///
/// The answer is decided here and the reading happens after it, which is the one
/// thing streaming cost this route: a file that opens and then cannot be read
/// through — truncated under the reader, a disk that went wrong midway — is met
/// once the status and the length have already gone out, so it cannot become a
/// refusal the way an unopenable file still does. What the caller gets is a
/// transfer that ends short of the length it was promised. The explorer asks for
/// these bytes rather than pointing an `<img>` at them, so what a reader meets
/// is a request that failed after it had been answered — its own sentence, and
/// its own offer to try again, which is what recovers this where the file can be
/// read after all. A caller that did point an `<img>` at the route gets a broken
/// image and no sentence at all. The one account of why is the line below: with
/// nothing there, a `serve_file` that says it served something would be
/// indistinguishable from one that did.
fn served(path: &EntryPath, file: LocalFile, from: &'static str) -> Response {
    let bytes = file.len();
    // The Entry Path is not in the event and never will be (spec: EL-1). What is
    // worth recording is that a request was answered, from where, and how much
    // it came to.
    info!(
        operation = "serve_file",
        from, bytes, "served an Entry's plaintext",
    );
    let media = classify(path);
    let mut answer = Response::builder().header(header::CONTENT_TYPE, media.content_type);
    // Named only where the explorer does not draw the file. Bytes served as
    // `application/octet-stream` are ones a browser saves rather than shows, and
    // with nothing to go on it saves them as `file` with no extension — so the
    // answer says what they are called. A format the explorer draws gets no
    // header at all: the explorer reads those bytes itself to draw them, which
    // is what an answer with no disposition already means, and naming a file
    // nobody is saving would only put the person's own file name on every
    // picture's answer for nothing to read it.
    if !media.openable {
        answer = answer.header(header::CONTENT_DISPOSITION, attachment_named(path));
    }
    answer
        // The user's own plaintext. A shared cache must not keep it and a
        // browser must not write it to disk, which is what `no-store` says;
        // the spike's `public, max-age=86400` said the opposite of both.
        .header(header::CACHE_CONTROL, "private, no-store")
        // Stated, because a streamed body cannot be measured by whoever encodes
        // it: without this the answer goes out chunked and the browser is told
        // nothing about how much is coming. It is known here, off the handle the
        // file was measured from, so there is nothing to be gained by leaving it
        // out — and a `HEAD` of this route is answered out of it.
        .header(header::CONTENT_LENGTH, bytes)
        .body(Body::from_stream(
            stream::try_unfold(file, |mut file| async move {
                let mut buffer = vec![0; 64 * 1024];
                let filled = file.read(&mut buffer).await?;
                if filled == 0 {
                    return Ok::<Option<(Vec<u8>, LocalFile)>, coffret_device::Error>(None);
                }
                buffer.truncate(filled);
                Ok(Some((buffer, file)))
            })
            .inspect_err(record_stream_failure),
        ))
        .expect("a response built from constant or already-validated headers is well formed")
}

/// The `Content-Disposition` that saves a download under the Entry's own name.
///
/// The name is the last component of the Entry Path, which is the person's own
/// name for their file and nothing this server chose — so it arrives as
/// anything a name may be (spec: EP-1, EP-2), a quote or a line break included,
/// and the value is built so that none of that can end the header early or
/// start another. Built, not formatted: two spellings of one name, each
/// admitting only what its own grammar admits.
///
/// `filename*=UTF-8''…` carries the real name, percent-encoded per RFC 8187:
/// every byte outside the attribute characters that grammar allows travels as
/// `%XX`, so a quote, a semicolon or a line break is three inert characters.
/// Every current browser reads this one and prefers it.
///
/// `filename="…"` is the fallback for whatever reads only the older form, and a
/// quoted-string admits printable ASCII less `"` and `\`, which would end or
/// escape it. So anything else — a control character, a non-ASCII letter, the
/// two it cannot hold — becomes `_`, one per character: the name is legible and
/// the right length rather than exact, and the exact one is beside it.
fn attachment_named(path: &EntryPath) -> HeaderValue {
    let name = path.as_str().rsplit('/').next().unwrap_or(path.as_str());
    let fallback: String = name
        .chars()
        .map(|c| match c {
            ' '..='~' if c != '"' && c != '\\' => c,
            _ => '_',
        })
        .collect();
    let mut encoded = String::with_capacity(name.len());
    for byte in name.bytes() {
        match byte {
            b'a'..=b'z'
            | b'A'..=b'Z'
            | b'0'..=b'9'
            | b'!'
            | b'#'
            | b'$'
            | b'&'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~' => encoded.push(char::from(byte)),
            other => encoded.push_str(&format!("%{other:02X}")),
        }
    }
    HeaderValue::from_str(&format!(
        "attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}"
    ))
    .expect("a value built from printable ASCII alone is a header value")
}

/// Records a body that stopped midway out, by what refused rather than by
/// which file it was about.
///
/// The Entry Path stays out of this event as it stays out of the one above
/// (spec: EL-1). Nor does the refusal's own message go in: a read off this
/// device's disk is reported as a local I/O refusal, and the `io::Error` under
/// one is free to be a custom error whose message repeats the path it was
/// refused on. What goes in is the refusal's log-safe rendering — the operation
/// and the error kind (spec: EL-3) — which is enough for the one thing worth
/// having here: that a request this server has already called answered did not
/// finish going out.
fn record_stream_failure(cause: &Error) {
    warn!(
        operation = "serve_file",
        error = %cause.redacted(),
        "an Entry's plaintext stopped part way out",
    );
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Arc;

    use axum::response::IntoResponse;
    use coffret_device::Surfaced;
    use coffret_local_fs::UnixFs;
    use coffret_logging::testing::CapturedLogs;
    use coffret_model::{Generation, LibraryId, MasterKey, MasterKeyEpoch};
    use coffret_usecase::commit::ShortKeyring;
    use coffret_usecase::{
        InMemoryIndex, InMemoryStore, LibraryKeys, LocalIoError, LocalOperation,
    };
    use tracing::Level;

    use super::*;
    use crate::entry_paths::entry_path;

    /// A Library open over a catalog that holds nothing.
    ///
    /// Which is all the case below needs: an Entry Path the catalog has no
    /// current Entry at is exactly the state a row that outlived its Entry
    /// leaves behind, and nothing here reaches Storage or the disk to find that
    /// out.
    fn library_over_an_empty_catalog() -> OpenLibrary {
        OpenLibrary {
            store: Arc::new(InMemoryStore::new(64)),
            index: Arc::new(InMemoryIndex::new()),
            local_fs: Arc::new(UnixFs::new()),
            trash: Arc::new(UnixFs::new()),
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
        }
    }

    // EP-10: another device removed the Container the Entry lived in, and the
    // row this device wrote when it placed the file outlives it. The route goes
    // on to serve the file as one of this device's own rather than failing, and
    // the whole of that reading is the branch this holds: the pattern is written
    // against the refusal the device layer really makes, so a variant renamed on
    // that side stops here rather than leaving an arm that quietly never matches
    // and a standing file answered as a failure.
    #[tokio::test]
    async fn a_row_that_outlived_its_entry_is_read_as_such_and_not_as_a_failure() {
        let answer = library_over_an_empty_catalog()
            .open_local_file(&entry_path("albums/spring.jpg"))
            .await;
        // Unwrapped by hand: an open file is not something a failure message can
        // be made of, so there is nothing for `expect_err` to print.
        let Err(refusal) = answer else {
            panic!("a catalog holding no current Entry cannot answer with a file");
        };

        assert!(
            row_outlived_its_entry(&refusal),
            "expected the branch that goes on to read the file to take this, got {refusal:?}",
        );
    }

    /// What an open that found the set short leaves waiting: a set of three,
    /// one position of it established as lost (spec: KL-15).
    fn short() -> ShortKeyring {
        ShortKeyring::new(Generation::FIRST, 3, 1, 0)
    }

    /// The reasons of what the work answer's own findings hold.
    fn heard(state: &ServerState) -> Vec<&'static str> {
        state
            .read_findings
            .listed()
            .into_iter()
            .map(|found| found.finding.reason)
            .collect()
    }

    // KL-15, LA-33: a fetch that finds the file already placed, where it is
    // the first since the open, has taken the open's finding; the work
    // answer says it rather than nobody.
    #[test]
    fn what_an_already_present_fetch_carries_is_said() {
        let state = Arc::new(ServerState::new(None, library_over_an_empty_catalog()));
        let fetched = EntryFetchOutcome {
            short: Some(short()),
            ..EntryFetchOutcome::of(EntryFetch::AlreadyPresent)
        };

        assert!(
            answered_by(&state, &entry_path("albums/spring.jpg"), true, fetched).is_ok(),
            "a file already here is answered",
        );
        assert_eq!(heard(&state), ["keyring_degraded"]);
    }

    // KL-15, LA-33: a declined Entry is refused as every declined Entry is,
    // and what its fetch carried of the Keyring is said in the work answer.
    #[tokio::test]
    async fn what_a_declined_fetch_carries_is_said_beside_the_refusal() {
        let state = Arc::new(ServerState::new(None, library_over_an_empty_catalog()));
        let surfaced = Surfaced::LocallyChanged {
            path: entry_path("albums/spring.jpg"),
        };
        let fetched = EntryFetchOutcome {
            short: Some(short()),
            ..EntryFetchOutcome::of(EntryFetch::Surfaced(surfaced.clone()))
        };

        let Err(refusal) = answered_by(&state, &entry_path("albums/spring.jpg"), true, fetched)
        else {
            panic!("a declined Entry is refused");
        };
        assert_eq!(heard(&state), ["keyring_degraded"]);

        // The one refusal a declined Entry is answered with, and nothing of
        // the Keyring in it.
        let (refused, expected) = (
            refusal.into_response(),
            ApiError::declined(&surfaced).into_response(),
        );
        assert_eq!(refused.status(), expected.status());
        let body = |answer: Response| async move {
            axum::body::to_bytes(answer.into_body(), usize::MAX)
                .await
                .expect("a refusal's body reads whole")
        };
        assert_eq!(body(refused).await, body(expected).await);
    }

    // A name is anything EP-2 does not exclude, and EP-2 excludes neither a line
    // break nor a backslash. Neither may end the header or escape the quoted
    // fallback: both become `_` there, and travel percent-encoded in the name
    // a browser actually uses.
    #[test]
    fn a_name_that_could_split_the_header_stays_inside_it() {
        let value = attachment_named(&entry_path("books/one\r\nSet-Cookie: x\\y.txt"));
        assert_eq!(
            value.to_str().expect("the value is ASCII"),
            "attachment; filename=\"one__Set-Cookie: x_y.txt\"; \
             filename*=UTF-8''one%0D%0ASet-Cookie%3A%20x%5Cy.txt",
        );
    }

    // EL-1, EL-3: a read that fails once the status and the length have gone
    // out cannot become a refusal, so this event is the only account of it. The
    // `io::Error` it carries is not always the operating system's own — a
    // custom one repeats the local path in its message — and the event keeps
    // the operation and the error kind and neither copy of that path.
    #[test]
    fn a_stream_that_stops_part_way_records_no_local_path() {
        const PRIVATE_PATH: &str = "/Users/alice/Pictures/Family Tax Records/receipt.pdf";
        let logs = CapturedLogs::capture();

        record_stream_failure(&Error::Local(LocalIoError::new(
            LocalOperation::Reading,
            PRIVATE_PATH,
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("the read of {PRIVATE_PATH} was denied"),
            ),
        )));

        let event = logs.only(Level::WARN);
        assert_eq!(event.field("operation"), "serve_file");
        assert_eq!(
            event.field("error"),
            "Device::Local: Local::Io(operation=read, kind=PermissionDenied)"
        );
        logs.assert_free_of(&[PRIVATE_PATH, "Family Tax Records"]);
    }
}
