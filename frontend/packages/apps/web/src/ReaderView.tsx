import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';

import { getBeside, getFile, getListing, readAhead, type Listing } from '@coffret/api';

import { drawnPages } from './drawn';
import { LIBRARY_ROOT } from './location';
import { parentOf } from './prospective';
import { LAYER, SHADOW, SHEET_COLOR } from './theme';
import { ReconnectOffer, type Offer } from './ReconnectOffer';
import { refusedAsRanOut } from './ranOut';
import {
  aheadIn,
  coverSheetSize,
  readsOnFrom,
  sheetShows,
  sheetWanted,
  UNSUPPORTED,
  type Counter,
  type Shape,
  type Sheeted,
  type SheetShows,
} from './sheet';
import { said, type Asked } from './useAsked';

/** How far ahead and behind the reader keeps pages ready. */
const PREFETCH_RADIUS = 3;

/** What the reader has to show for the picture it draws. */
type Shown =
  | { status: 'loading' }
  | { status: 'ready'; url: string }
  /**
   * A read that came to nothing: `cancelled` where the person's Stop withdrew
   * it, which is no failure and is said as plainly as a wait is, and otherwise
   * refused.
   */
  | { status: 'failed'; message: string; ranOut: boolean; cancelled: boolean };

/**
 * The reader: a dark sheet over the right of the tree, showing the row the
 * tree's focus is on.
 *
 * It follows the focus and holds no place of its own. The keys stay with the
 * tree, and while the sheet is open its `↑`/`↓` go from file to file in
 * reading order (see [`readOn`](./tree)): down the pages of a folder is
 * paging, and off the end of it is the first file of the next folder — a
 * file the reader cannot draw included, which the sheet says it cannot show.
 * A folder is shown where the focus is put on its row, and from a folder row,
 * open or closed, `↑`/`↓` go to the row drawn beside it — the next folder's
 * cover, say — rather than into a closed folder. It binds no keys to paging:
 * `←`/`→` are the tree's, opening and closing folders, and a book bound
 * right-to-left pages the other way from one bound left-to-right, which is
 * what made arrows that turned pages confusing. What it shows (see
 * [`sheetShows`](./sheet)) is an image filling the sheet, a folder's first
 * image as a smaller cover on a stack of sheets with what the folder holds
 * under it, or a sentence for a file a browser draws nothing from.
 *
 * It leaves a strip of the tree uncovered on the left, so the rows being
 * walked stay in sight — and in reach: a click on one moves the focus, and the
 * sheet follows. It covers the tree's height and no more, which leaves the
 * Activity panel below it uncovered, where it says what is being fetched —
 * and opening the panel shortens the sheet with the tree rather than covering it.
 * `Escape` or its close button closes it; a click on it does nothing, since it
 * is where the pointer rests while somebody reads.
 *
 * A page this device does not have yet is fetched by the same request as any
 * other; what it costs is a placeholder while it is in flight, and a sentence
 * and a retry where it was refused. Neither is a screen a reader is stuck on.
 * A folder's cover is read ahead (see [`sheetWanted`](./sheet)): fetched where
 * this device does not have it, and setting none of the folder coming, so
 * walking past a run of folders fetches one image of each and no more.
 *
 * Near the end of a folder it reads ahead into the next (see
 * [`readsOnFrom`](./sheet)): it asks the server which file comes after the
 * folder's last, lists that file's folder — which sets the server reading the
 * fronts of its Containers — and reads its first pages ahead, so that reading
 * off the end of one folder lands on a page already here. None of that sets
 * the next folder coming, which would stop the fill of the one being read;
 * the first page read there once the focus steps in does.
 */
export function ReaderView({
  row,
  asked,
  counter,
  discarded,
  escapable,
  onClose,
  onFetching,
  fetchStops = 0,
  onFetched,
  reconnect,
  readsOnInto,
}: {
  /** The row the tree's focus is on. */
  row: Sheeted;
  /** A folder row's own listing as far as it has been asked, which its cover and count come out of. */
  asked: Asked<Listing> | undefined;
  /** Where the row stands among the rows beside it (see [`counterOf`](./sheet)). */
  counter: Counter | null;
  discarded: number;
  /**
   * Whether `Escape` is the sheet's: not while a dialog stands over the
   * screen, whose own `Escape` it is.
   */
  escapable: boolean;
  onClose: () => void;
  onFetching: (name: string | null) => void;
  /**
   * How many times the Stop on this reader's fetch was pressed in the
   * Activity panel: each change withdraws the read the sheet is waiting on
   * (spec: LA-37).
   */
  fetchStops?: number;
  /**
   * The file reading on from `from` lands on, where it is not the whole
   * Library's next — while the tree is filtered, the next file inside it (see
   * [`readInside`](./readInside)) — so that what is read ahead is what reading
   * on will reach. The whole Library's next file where it is not given.
   */
  readsOnInto?: (from: string, signal: AbortSignal) => Promise<string | null>;
  /** A file this device did not have was fetched, and the rows naming it are stale. */
  onFetched: (path: string) => void;
  /**
   * The reconnect offered where a picture was refused because the permission
   * Storage is reached through ran out, and `null` on a Library whose Storage
   * no reconnect reaches.
   */
  reconnect: Offer | null;
}) {
  // Every picture this reader has drawn, by Entry Path — see [`drawn`](./drawn),
  // which holds them and is the one place they are revoked from. Pages are
  // read, and covers and the pages past the end of the folder read ahead, out
  // of the one cache: a cover read ahead is a first page already drawn, and
  // stepping onto it still reads it, which is what sets its folder coming.
  const [drawn] = useState(() => drawnPages(getFile, readAhead));

  const [shown, setShown] = useState<Shown>({ status: 'loading' });
  const [attempt, setAttempt] = useState(0);

  const shows = sheetShows(row, asked);
  const wanted = sheetWanted(row, shows, PREFETCH_RADIUS);
  const path = wanted.shown?.path;
  const name = wanted.shown?.name;
  const remote = wanted.shown?.state === 'remote';
  const ahead = wanted.ahead;

  useEffect(() => {
    if (path === undefined || name === undefined) {
      return;
    }
    const held = drawn.held(path);
    if (held !== undefined) {
      setShown({ status: 'ready', url: held });
      // A page read ahead is drawn at once, and read all the same: the read is
      // what tells the server its folder is being read (see `drawn`).
      if (!ahead) {
        void drawn.load(path);
      }
      return;
    }
    let live = true;
    setShown({ status: 'loading' });
    onFetching(name);
    void drawn.load(path, ahead).then(
      (url) => {
        // Nothing to show where the answer came back to a key this device has
        // given up: it was revoked as it landed, and the picture it was is
        // already being asked for again by the attempt the discard started.
        if (!live || url === undefined) {
          return;
        }
        // The request is over either way, and the panel's line is about a
        // request in flight: cleared here rather than only when the focus moves
        // on, or the panel would go on saying "fetching" over a picture on the
        // screen.
        onFetching(null);
        setShown({ status: 'ready', url });
        if (remote) {
          // The file is on this device now, so a row still saying `remote` is
          // stale. Which rows changed is the server's to say, so the listing is
          // asked again rather than edited here.
          onFetched(path);
        }
      },
      (refused: unknown) => {
        if (live) {
          onFetching(null);
          // A read the panel's Stop withdrew: the file being placed is placed
          // whole all the same, and the try again beside it reads it.
          const cancelled = isAbort(refused);
          setShown({
            status: 'failed',
            message: cancelled ? `stopped fetching ${name}` : said(refused),
            ranOut: refusedAsRanOut(refused),
            cancelled,
          });
        }
      },
    );
    return () => {
      live = false;
      onFetching(null);
    };
  }, [path, name, remote, ahead, attempt, drawn, onFetching, onFetched]);

  // The panel's Stop on this reader's own fetch of one file (spec: LA-37): the
  // read the sheet is waiting on is withdrawn, and the wait above hears the
  // abort.
  const stops = useRef(fetchStops);
  useEffect(() => {
    if (stops.current === fetchStops) {
      return;
    }
    stops.current = fetchStops;
    if (path !== undefined) {
      drawn.stop(path);
    }
  }, [fetchStops, path, drawn]);

  // Near the end of a folder, the first pages of the next one, read ahead (see
  // the comment on `ReaderView`). Asked once per folder end rather than once
  // per page turned near it: the file read on from is the folder's last
  // whichever of its last pages the focus is on. A fetch ahead that fails is let go of quietly — it is a
  // guess, and the page it was for is asked for again, and answered for on
  // the screen, when the focus lands on it.
  const from = readsOnFrom(row);
  // Taken when the folder's end is reached, and a later change not followed: a
  // filter changed while the focus is near the end leaves a guess read ahead,
  // and nothing more.
  const readsOnIntoNow = useRef(readsOnInto);
  readsOnIntoNow.current = readsOnInto;
  const [across, setAcross] = useState<{ from: string; pages: string[] } | null>(null);
  useEffect(() => {
    if (from === null) {
      return;
    }
    const aborter = new AbortController();
    const into =
      readsOnIntoNow.current?.(from, aborter.signal) ??
      getBeside(from, false, { signal: aborter.signal }).then(({ next }) => next);
    void into
      .then(async (next) => {
        if (next === null || parentOf(next) === parentOf(from)) {
          return;
        }
        const listing = await getListing(parentOf(next), aborter.signal);
        if (aborter.signal.aborted) {
          return;
        }
        const pages = aheadIn(listing, next, PREFETCH_RADIUS);
        setAcross({ from, pages });
        for (const page of pages) {
          void drawn.load(page, true).catch(() => undefined);
        }
      })
      .catch(() => undefined);
    return () => aborter.abort();
  }, [from, drawn]);
  const acrossKey = across !== null && across.from === from ? JSON.stringify(across.pages) : null;

  // What is kept ready follows the focus: the picture drawn and the pages
  // around it, and nothing else — a long folder walked from end to end does
  // not leave the page holding every picture of it.
  //
  // Keyed by the list's contents, spelled as one string, since the list itself
  // is a new array on every render and the effect is about which pages.
  const aroundKey = wanted.around === null ? null : JSON.stringify(wanted.around);
  useEffect(() => {
    if (aroundKey === null) {
      return;
    }
    const around = JSON.parse(aroundKey) as string[];
    const keep = new Set<string>(around);
    if (path !== undefined) {
      keep.add(path);
    }
    // And the pages read ahead past the end of the folder, while the focus is
    // still near it.
    if (acrossKey !== null) {
      for (const page of JSON.parse(acrossKey) as string[]) {
        keep.add(page);
      }
    }
    for (const page of around) {
      // A page that would not prefetch is not this row's problem. It is asked
      // for again — and answered for, on the screen — when the focus lands on
      // it.
      void drawn.load(page).catch(() => undefined);
    }
    drawn.keepOnly(keep);
  }, [aroundKey, acrossKey, path, drawn]);

  // What a lock takes back. The pictures this reader is holding are plaintext
  // the Master Key made, and a lock ends this server's hold on that key — so
  // they go with it: the one on the screen and every one prefetched around it.
  const gone = useRef(discarded);
  useEffect(() => {
    if (gone.current === discarded) {
      return;
    }
    gone.current = discarded;
    drawn.discard();
    // The picture on the screen was drawn from a URL that has just been
    // revoked, so it comes off in the same breath rather than one render later
    // — and what replaces it is the asking, which is what this screen shows
    // while a picture is on its way. The answer to it is the refusal, while the
    // server is locked, and the picture itself if it is not.
    setShown({ status: 'loading' });
    setAttempt((made) => made + 1);
  }, [discarded, drawn]);

  // `Escape` closes the sheet, and nothing else here is a key: the rest go to
  // the tree, whose focus the sheet follows. One something else took first —
  // the actions menu closing over the sheet — is not the sheet's.
  useEffect(() => {
    if (!escapable) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) {
        return;
      }
      event.preventDefault();
      onClose();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [escapable, onClose]);

  // Closing the reader is this page dropping every picture it held.
  useEffect(() => {
    // React mounts an effect twice in development, and what holds the pictures
    // outlives both mounts, so the first one's teardown must not leave the
    // second refusing to keep what it fetches. Both run in one synchronous
    // batch, well before any request of the first can have answered.
    drawn.reopened();
    return () => drawn.closed();
  }, [drawn]);

  const where = parentOf(row.path);
  const retry = () => setAttempt((made) => made + 1);

  return (
    <section aria-label="Reader" className="sheet" style={SHEET}>
      <header style={HEADER}>
        <div style={{ flex: 1, minWidth: 0 }}>
          <p style={{ margin: 0, fontSize: 12, color: SHEET_COLOR.dim, overflowWrap: 'anywhere' }}>
            {where === '' ? LIBRARY_ROOT : where}
          </p>
          <h2 style={TITLE}>
            {row.kind === 'folder' ? <FolderMark /> : <FileMark />}
            <span style={{ minWidth: 0, overflowWrap: 'anywhere' }}>{row.name}</span>
          </h2>
        </div>
        {counter !== null && (
          <span aria-label="position" style={{ fontSize: 13, color: SHEET_COLOR.dim, whiteSpace: 'nowrap' }}>
            {counter.at} / {counter.of}
          </span>
        )}
        <button type="button" aria-label="Close" title="Close (Esc)" onClick={onClose} style={CLOSE}>
          <svg aria-hidden width={14} height={14} viewBox="0 0 14 14">
            <path d="M2 2l10 10M12 2L2 12" stroke="currentColor" strokeWidth={1.6} strokeLinecap="round" />
          </svg>
        </button>
      </header>
      <div style={BODY}>
        <Body
          row={row}
          shows={shows}
          shown={shown}
          onRetry={retry}
          reconnect={reconnect}
        />
      </div>
    </section>
  );
}

/** The sheet under its header, for what it shows. */
function Body({
  row,
  shows,
  shown,
  onRetry,
  reconnect,
}: {
  row: Sheeted;
  shows: SheetShows;
  shown: Shown;
  onRetry: () => void;
  reconnect: Offer | null;
}) {
  switch (shows.kind) {
    case 'image':
      return (
        <Picture
          shown={shown}
          name={shows.file.name}
          alt={shows.file.name}
          remote={shows.file.state === 'remote'}
          onRetry={onRetry}
          reconnect={reconnect}
          style={{ flex: 1, minHeight: 0, maxWidth: '100%', objectFit: 'contain' }}
        />
      );
    case 'folder':
      return <FolderCover row={row} shows={shows} shown={shown} onRetry={onRetry} reconnect={reconnect} />;
    case 'unsupported':
      return (
        <div style={{ textAlign: 'center', padding: 16 }}>
          <p style={{ margin: 0, fontSize: 15, fontWeight: 600, overflowWrap: 'anywhere' }}>{shows.name}</p>
          <p style={{ margin: '6px 0 0', fontSize: 13, color: SHEET_COLOR.dim }}>{UNSUPPORTED}</p>
        </div>
      );
  }
}

/** A folder on the sheet: its cover on a stack of sheets, and under it its name and what it holds. */
function FolderCover({
  row,
  shows,
  shown,
  onRetry,
  reconnect,
}: {
  row: Sheeted;
  shows: Extract<SheetShows, { kind: 'folder' }>;
  shown: Shown;
  onRetry: () => void;
  reconnect: Offer | null;
}) {
  // The shape of what the cover drew, kept with the address it was drawn from
  // so that the cover of the folder before never shapes this one's stack.
  const [drawn, setDrawn] = useState<{ url: string; shape: Shape } | null>(null);
  const url = shows.cover !== null && shown.status === 'ready' ? shown.url : null;
  const shape = drawn !== null && drawn.url === url ? drawn.shape : null;
  return (
    <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 16, maxWidth: '100%' }}>
      <Stack shape={shape}>
        {shows.cover !== null ? (
          <Picture
            shown={shown}
            name={shows.cover.name}
            alt={`cover of ${row.name}`}
            remote={shows.cover.state === 'remote'}
            onRetry={onRetry}
            reconnect={reconnect}
            onShape={(drawnShape) => url !== null && setDrawn({ url, shape: drawnShape })}
            style={{ maxWidth: '100%', maxHeight: '100%', objectFit: 'contain', display: 'block' }}
          />
        ) : (
          <span style={{ color: SHEET_COLOR.dim, fontSize: 13, textAlign: 'center', padding: 12 }}>
            {shows.refused ?? shows.note}
          </span>
        )}
      </Stack>
      <div style={{ textAlign: 'center' }}>
        <p style={{ margin: 0, fontSize: 15, fontWeight: 600, overflowWrap: 'anywhere' }}>{row.name}</p>
        <p style={{ margin: '4px 0 0', fontSize: 13, color: SHEET_COLOR.dim }}>{shows.caption}</p>
      </div>
    </div>
  );
}

/**
 * The cover's place: a sheet holding the cover — or the line saying there is
 * none — with two more behind it, each set a step down and to the right, so
 * the edges showing below and beside it read as a stack of pages. None is
 * turned: sheets fanned at angles read as a shape of their own before they
 * read as paper. The sheets take the cover's shape, wide for a wide one (see
 * [`coverSheetSize`](./sheet)). Smaller than a page is drawn, so a folder is
 * never taken for the first page in it.
 */
function Stack({ shape, children }: { shape: Shape | null; children: ReactNode }) {
  const sheet = coverSheetSize(shape);
  return (
    <div
      style={{
        position: 'relative',
        width: sheet.width + 2 * STACK_STEP,
        height: sheet.height + 2 * STACK_STEP,
        maxWidth: '100%',
      }}
    >
      {[
        { offset: 2 * STACK_STEP, ink: SHEET_COLOR.stackFar },
        { offset: STACK_STEP, ink: SHEET_COLOR.stackNear },
      ].map(({ offset, ink }) => (
        <div
          key={offset}
          aria-hidden
          style={{ ...STACK_SHEET, background: ink, transform: `translate(${offset}px, ${offset}px)` }}
        />
      ))}
      <div
        style={{
          ...STACK_SHEET,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
          overflow: 'hidden',
          background: SHEET_COLOR.stackFront,
        }}
      >
        {children}
      </div>
    </div>
  );
}

/** One picture, through the states its request goes through. */
function Picture({
  shown,
  name,
  alt,
  remote,
  onRetry,
  reconnect,
  onShape,
  style,
}: {
  shown: Shown;
  /** The file's name, as the wait names it. */
  name: string;
  alt: string;
  remote: boolean;
  onRetry: () => void;
  reconnect: Offer | null;
  /** Told the shape of the picture once it is drawn. */
  onShape?: (shape: Shape) => void;
  style: CSSProperties;
}) {
  switch (shown.status) {
    case 'loading':
      // The wait is the same request either way, and only one of the two waits
      // has anything to explain: a picture this device already has is read off
      // its own disk, and saying it was not there would be saying the opposite
      // of what the row it was opened from says (spec: EP-10).
      return (
        <p style={{ color: SHEET_COLOR.dim, textAlign: 'center', margin: 0, padding: 12 }}>
          fetching {name}…
          {remote && (
            <>
              <br />
              <span style={{ fontSize: 12 }}>
                this device does not have it yet, so it is being brought over
              </span>
            </>
          )}
        </p>
      );
    case 'failed':
      return (
        <div style={{ textAlign: 'center', maxWidth: 520, padding: 16 }}>
          <p style={{ color: shown.cancelled ? SHEET_COLOR.dim : SHEET_COLOR.refused }}>{shown.message}</p>
          {/* A picture refused because the permission ran out is one no retry
              brings back: the reconnect is offered above it, and the retry
              stays for once the permission is renewed. */}
          {shown.ranOut && reconnect !== null && (
            <div style={{ color: SHEET_COLOR.text, fontSize: 13, margin: '13px 0' }}>
              <ReconnectOffer offer={reconnect} ink={SHEET_COLOR} />
            </div>
          )}
          <button
            onClick={onRetry}
            style={{
              border: `1px solid ${SHEET_COLOR.border}`,
              background: SHEET_COLOR.raised,
              color: SHEET_COLOR.text,
              font: 'inherit',
              padding: '5px 14px',
              borderRadius: 4,
              cursor: 'pointer',
            }}
          >
            try again
          </button>
        </div>
      );
    case 'ready':
      return (
        <img
          src={shown.url}
          alt={alt}
          style={style}
          onLoad={(event) =>
            onShape?.({ width: event.currentTarget.naturalWidth, height: event.currentTarget.naturalHeight })
          }
        />
      );
  }
}

function FolderMark() {
  return (
    <svg aria-hidden width={16} height={16} viewBox="0 0 16 16" style={{ flex: 'none' }}>
      <path
        d="M1.5 3.5h4.2l1.5 1.5h7.3v7.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z"
        fill="none"
        stroke="currentColor"
        strokeWidth={1.1}
        strokeLinejoin="round"
      />
    </svg>
  );
}

function FileMark() {
  return (
    <svg aria-hidden width={16} height={16} viewBox="0 0 24 24" style={{ flex: 'none' }}>
      <path d="M6 2.5h8l4 4v15H6z" fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinejoin="round" />
      <path d="M14 2.5v4h4" fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinejoin="round" />
    </svg>
  );
}

/**
 * The strip of the tree the sheet leaves uncovered on its left: about 380px,
 * given back to the sheet on a narrow window so that it keeps 480px where it
 * can, and never under 64px, so a sliver of the rows being walked always
 * shows.
 */
export const SHEET_LEFT = 'max(64px, min(380px, calc(100% - 480px)))';

/** How far each sheet behind the cover is set down and to the right of the one before it. */
const STACK_STEP = 6;

const SHEET: CSSProperties = {
  position: 'absolute',
  top: 0,
  bottom: 0,
  right: 0,
  left: SHEET_LEFT,
  display: 'flex',
  flexDirection: 'column',
  background: SHEET_COLOR.ground,
  color: SHEET_COLOR.text,
  borderLeft: `1px solid ${SHEET_COLOR.border}`,
  boxShadow: SHADOW.sheet,
  zIndex: LAYER.sheet,
};

const HEADER: CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  gap: 12,
  padding: '10px 12px 10px 16px',
  borderBottom: `1px solid ${SHEET_COLOR.border}`,
};

const TITLE: CSSProperties = {
  margin: '2px 0 0',
  display: 'flex',
  alignItems: 'center',
  gap: 6,
  fontSize: 15,
  fontWeight: 600,
};

const CLOSE: CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  width: 28,
  height: 28,
  border: `1px solid ${SHEET_COLOR.border}`,
  background: SHEET_COLOR.raised,
  color: SHEET_COLOR.text,
  borderRadius: 4,
  cursor: 'pointer',
};

const BODY: CSSProperties = {
  flex: 1,
  minHeight: 0,
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  justifyContent: 'center',
  padding: 12,
};

/** One sheet of the stack, leaving room on the right and below for the two set behind it. */
const STACK_SHEET: CSSProperties = {
  position: 'absolute',
  top: 0,
  left: 0,
  right: 2 * STACK_STEP,
  bottom: 2 * STACK_STEP,
  borderRadius: 3,
  border: `1px solid ${SHEET_COLOR.stackEdge}`,
};

/** Whether a read failed because it was withdrawn, rather than refused. */
function isAbort(refused: unknown): boolean {
  return refused instanceof DOMException && refused.name === 'AbortError';
}
