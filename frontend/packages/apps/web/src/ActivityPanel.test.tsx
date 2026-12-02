import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, expect, it, onTestFinished, vi } from 'vitest';

import { ActivityPanel, SHORTCUTS, SHOW_FAILURES } from './ActivityPanel';
import type { Finding, Freeze, Refused } from '@coffret/api';

import { ANSWER_HOLDS, entryOf, type Entry, type Running } from './activity';
import { LOCKED, UNLOCK, type UnlockOffer } from './Locked';
import { RAN_OUT, RECONNECTING } from './reconnect';
import type { Offer } from './ReconnectOffer';
import { CHECKING } from './refresh';
import { COLOR } from './theme';
import type { Trouble } from './retry';

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const QUIET = { running: false, waiting: false, said: null, refused: null, ask: () => undefined };

function entry(over: Partial<Entry> = {}): Entry {
  return {
    key: 'server:1',
    at: '2026-10-30T09:00:00Z',
    outcome: 'success',
    text: 'added 3 files to the Library',
    retry: null,
    retryAs: null,
    standing: false,
    settled: false,
    ranOut: false,
    answers: false,
    ...over,
  };
}

const STOPPED_BOOK = entry({
  key: 'server:2',
  outcome: 'failure',
  text: "could not pack books/vol-1 — the Library's Storage did not answer",
  retry: { flow: 'freeze', folder: 'books/vol-1' },
  retryAs: 'pack again',
  standing: true,
});

function panel({
  running = [],
  entries = [],
  trouble = null,
  onRetry = () => undefined,
  onStop = () => undefined,
  locked = null,
  reconnect = null,
}: {
  running?: Running[];
  entries?: Entry[];
  trouble?: Trouble | null;
  onRetry?: (entry: Entry) => void;
  onStop?: (ask: StopAsk) => void;
  locked?: UnlockOffer | null;
  reconnect?: Offer | null;
} = {}) {
  return render(
    <ActivityPanel
      running={running}
      entries={entries}
      trouble={trouble}
      onRetry={onRetry}
      onStop={onStop}
      refresh={QUIET}
      reconnect={reconnect}
      locked={locked}
    />,
  );
}

function toggle(): HTMLElement {
  return screen.getByRole('button', { name: 'Activity' });
}

// Collapsed by default: one row, saying what is running and how far the first
// of it has got, and no list. The Library's name is the header's, not the row's.
it('starts collapsed, as one row saying what is running', () => {
  panel({
    running: [
      { key: 'adding', text: 'sending 188 files to Vol. 06', progress: 0.6, stop: null, ending: null },
      { key: 'sync', text: 'backing up what was added…', progress: null, stop: null, ending: null },
    ],
  });
  expect(toggle().getAttribute('aria-expanded')).toBe('false');
  expect(screen.getByText('sending 188 files to Vol. 06 · 1 more')).toBeTruthy();
  expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('60');
  expect(screen.queryByText('books')).toBeNull();
  expect(screen.queryByRole('heading', { name: 'In progress' })).toBeNull();
});

// A failure does not open the panel: the badge is the signal.
it('counts the failures on a badge without opening', () => {
  panel({ entries: [STOPPED_BOOK, entry()] });
  expect(screen.getByText('1 failed')).toBeTruthy();
  expect(toggle().getAttribute('aria-expanded')).toBe('false');
  expect(screen.queryByRole('button', { name: 'pack again' })).toBeNull();
});

// Pressing the badge opens the panel at the newest failure standing: scrolled
// to, focused and lit for a moment — past a failure a later run settled.
it('opens at the first failure standing when the badge is pressed', () => {
  vi.useFakeTimers();
  // jsdom lays nothing out and has no scrollIntoView of its own to spy on.
  const scrolled = vi.fn();
  Element.prototype.scrollIntoView = scrolled;
  onTestFinished(() => {
    delete (Element.prototype as Partial<Element>).scrollIntoView;
  });
  const settled = entry({
    key: 'server:3',
    outcome: 'failure',
    text: 'could not fetch books/vol-2/001.jpg',
    settled: true,
  });
  panel({ entries: [entry(), settled, STOPPED_BOOK] });

  fireEvent.click(screen.getByRole('button', { name: `${SHOW_FAILURES} (1 failed)` }));
  expect(toggle().getAttribute('aria-expanded')).toBe('true');
  const items = within(screen.getByRole('region', { name: 'Earlier' })).getAllByRole('listitem');
  expect(document.activeElement).toBe(items[2]);
  expect(scrolled).toHaveBeenCalledTimes(1);
  expect(scrolled.mock.contexts[0]).toBe(items[2]);
  expect(items[2].style.background).not.toBe('');
  expect(items[0].style.background).toBe('');

  act(() => {
    vi.advanceTimersByTime(2000);
  });
  expect(items[2].style.background, 'and the light goes').toBe('');
  expect(toggle().getAttribute('aria-expanded'), 'while the panel stays open').toBe('true');
});

// The answer to a gesture takes the collapsed row ahead of what is running,
// in its outcome's colour, with the bar and the badge still there — until the
// next gesture, or until its moment runs out.
it('says the answer to a gesture in place of what is running for a moment', () => {
  vi.useFakeTimers();
  const now = Date.parse('2026-10-30T09:00:00.000Z');
  vi.setSystemTime(now);
  const unsupported = entry({
    key: 'page:1',
    at: new Date(now).toISOString(),
    outcome: 'notice',
    text: 'preview of this format is not supported yet',
    answers: true,
  });
  const running = [{ key: 'sync', text: 'backing up what was added…', progress: 0.5, stop: null, ending: null }];
  const entries = [unsupported, STOPPED_BOOK];
  const { unmount } = panel({ running, entries });

  const said = screen.getByText('preview of this format is not supported yet');
  expect(said.style.color).not.toBe('');
  expect(screen.queryByText('backing up what was added…')).toBeNull();
  expect(screen.getByRole('progressbar')).toBeTruthy();
  expect(screen.getByText('1 failed')).toBeTruthy();

  act(() => {
    vi.advanceTimersByTime(ANSWER_HOLDS);
  });
  expect(screen.queryByText('preview of this format is not supported yet')).toBeNull();
  expect(screen.getByText('backing up what was added…')).toBeTruthy();
  unmount();

  // Again, and this time the next gesture takes it away first.
  vi.setSystemTime(now);
  panel({ running, entries });
  expect(screen.getByText('preview of this format is not supported yet')).toBeTruthy();
  act(() => {
    vi.advanceTimersByTime(100);
  });
  fireEvent.keyDown(window, { key: 'ArrowDown' });
  expect(screen.queryByText('preview of this format is not supported yet')).toBeNull();
  expect(screen.getByText('backing up what was added…')).toBeTruthy();
});

// Expanded: the two groups, the finished entries with their outcome, and the
// Retry on the failure that offers one — and pressing it presses that entry's.
it('lists what is in progress and what is over once opened, with a Retry', () => {
  const onRetry = vi.fn();
  panel({
    running: [{ key: 'sync', text: 'backing up what was added…', progress: null, stop: null, ending: null }],
    entries: [STOPPED_BOOK, entry()],
    onRetry,
  });
  fireEvent.click(toggle());
  expect(toggle().getAttribute('aria-expanded')).toBe('true');

  const progress = within(screen.getByRole('region', { name: 'In progress' }));
  expect(progress.getByText('backing up what was added…')).toBeTruthy();
  expect(progress.queryByRole('button')).toBeNull();

  const over = within(screen.getByRole('region', { name: 'Earlier' }));
  const items = over.getAllByRole('listitem');
  expect(items).toHaveLength(2);
  expect(within(items[0]).getByRole('img', { name: 'Failed' })).toBeTruthy();
  expect(within(items[1]).getByRole('img', { name: 'Done' })).toBeTruthy();
  expect(within(items[1]).queryByRole('button')).toBeNull();

  fireEvent.click(over.getByRole('button', { name: 'pack again' }));
  expect(onRetry).toHaveBeenCalledWith(STOPPED_BOOK);

  // And closed again.
  fireEvent.click(toggle());
  expect(screen.queryByRole('region', { name: 'Earlier' })).toBeNull();
});

// A Retry that was refused says so beside the entry whose Retry it was.
it('says what a Retry was refused with beside its own entry', () => {
  panel({
    entries: [STOPPED_BOOK, entry()],
    trouble: { pressed: { flow: 'freeze', folder: 'books/vol-1' }, said: 'the Passphrase is required' },
  });
  fireEvent.click(toggle());
  const items = within(screen.getByRole('region', { name: 'Earlier' })).getAllByRole('listitem');
  expect(within(items[0]).getByText('the Passphrase is required')).toBeTruthy();
  expect(within(items[1]).queryByText('the Passphrase is required')).toBeNull();
});

// Nothing to clear: there is no such button.
it('offers no way to clear what is over', () => {
  panel({ entries: [entry()] });
  fireEvent.click(toggle());
  expect(screen.queryByRole('button', { name: /clear|dismiss/i })).toBeNull();
});

// While the Library is locked the row says Locked, quietly, with an Unlock,
// in place of the summary; looking for what is new is drawn disabled, and
// what the last press came to is said once, in the main area, not here.
it('says Locked and offers Unlock in place of the summary, with the sync icon disabled', () => {
  const ask = vi.fn();
  panel({
    running: [{ key: 'sync', text: 'backing up what was added…', progress: null, stop: null, ending: null }],
    locked: { asking: false, said: 'asking in the app', refused: null, ask },
  });
  const locked = screen.getByText(LOCKED);
  expect(locked.style.color).toBe(COLOR.dim);
  expect(locked.querySelector('svg')).toBeTruthy();
  expect(screen.queryByText('backing up what was added…')).toBeNull();
  expect(screen.queryByText('asking in the app')).toBeNull();
  expect((screen.getByRole('button', { name: CHECKING }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByRole('button', { name: UNLOCK }));
  expect(ask).toHaveBeenCalled();
  cleanup();

  panel();
  expect((screen.getByRole('button', { name: CHECKING }) as HTMLButtonElement).disabled).toBe(false);
  expect(screen.queryByRole('button', { name: UNLOCK })).toBeNull();
});

// `?` shows the tree's keyboard shortcuts, and the next key or press puts them
// away; nothing on the screen stands for them. Not while typing, nor under a
// dialog, whose keys are its own.
it('shows the keyboard shortcuts on ? and puts them away on the next key', () => {
  panel();
  expect(screen.queryByRole('button', { name: 'Keyboard shortcuts' })).toBeNull();
  expect(screen.queryByRole('tooltip')).toBeNull();

  fireEvent.keyDown(window, { key: '?' });
  const tip = within(screen.getByRole('tooltip', { name: 'Keyboard shortcuts' }));
  for (const [keys, what] of SHORTCUTS) {
    expect(tip.getByText(keys)).toBeTruthy();
    expect(tip.getByText(what)).toBeTruthy();
  }
  fireEvent.keyDown(window, { key: 'ArrowDown' });
  expect(screen.queryByRole('tooltip')).toBeNull();

  fireEvent.keyDown(window, { key: '?' });
  expect(screen.getByRole('tooltip')).toBeTruthy();
  fireEvent.pointerDown(window);
  expect(screen.queryByRole('tooltip')).toBeNull();

  const field = document.createElement('input');
  document.body.append(field);
  fireEvent.keyDown(field, { key: '?' });
  expect(screen.queryByRole('tooltip')).toBeNull();
  field.remove();
});

// LA-35: a line that can be stopped draws a Stop named by what it stops, and
// pressing it asks for that; a line asked to stop, or one finishing its
// commit, says so in the Stop's place and draws none.
it('draws a Stop where a line offers one, and says stopping or finishing in its place', () => {
  const onStop = vi.fn();
  panel({
    running: [
      {
        key: 'sync',
        text: 'backing up what was added…',
        progress: null,
        stop: { server: { sync: 3 } },
        ending: null,
      },
      { key: 'freeze', text: 'packing books/vol-1…', progress: null, stop: null, ending: 'finishing' },
      { key: 'fill', text: 'bringing over albums…', progress: null, stop: null, ending: 'stopping' },
    ],
    onStop,
  });
  fireEvent.click(toggle());
  const progress = within(screen.getByRole('region', { name: 'In progress' }));
  fireEvent.click(progress.getByRole('button', { name: 'Stop — backing up what was added…' }));
  expect(onStop).toHaveBeenCalledWith({ server: { sync: 3 } });
  expect(progress.getAllByRole('button')).toHaveLength(1);
  expect(progress.getByText('Finishing…')).toBeTruthy();
  expect(progress.getByText('Stopping…')).toBeTruthy();
});

// LA-34: a book or a folder still waiting in its queue draws a Stop of its
// own, and pressing it names that book or folder; one holding adds that was
// asked already says it is stopping instead.
it('draws a Stop on a book or a folder waiting in its queue', () => {
  const onStop = vi.fn();
  panel({
    running: [
      {
        key: 'queued-freeze:books/vol-2',
        text: 'waiting to pack books/vol-2',
        progress: null,
        stop: { server: { queued_freeze: 'books/vol-2' } },
        ending: null,
      },
      {
        key: 'queued-freeze:books/vol-3',
        text: 'waiting to pack books/vol-3',
        progress: null,
        stop: null,
        ending: 'stopping',
      },
      {
        key: 'queued-fill:letters',
        text: 'waiting to bring over letters',
        progress: null,
        stop: { server: { queued_fill: 'letters' } },
        ending: null,
      },
    ],
    onStop,
  });
  fireEvent.click(toggle());
  const progress = within(screen.getByRole('region', { name: 'In progress' }));
  fireEvent.click(progress.getByRole('button', { name: 'Stop — waiting to pack books/vol-2' }));
  expect(onStop).toHaveBeenCalledWith({ server: { queued_freeze: 'books/vol-2' } });
  fireEvent.click(progress.getByRole('button', { name: 'Stop — waiting to bring over letters' }));
  expect(onStop).toHaveBeenCalledWith({ server: { queued_fill: 'letters' } });
  expect(progress.getAllByRole('button')).toHaveLength(2);
  expect(progress.getByText('Stopping…')).toBeTruthy();
});

// LA-37: the reader's fetch keeps its own line and Stop beside a fill bringing
// its folder over, and each Stop asks only for its own line.
it("draws the reader's fetch with its own Stop beside a fill", () => {
  const onStop = vi.fn();
  panel({
    running: [
      {
        key: 'fill',
        text: 'bringing over letters',
        progress: 0.25,
        stop: { server: { fill: 2 } },
        ending: null,
      },
      {
        key: 'fetching',
        text: 'fetching letters/001.jpg…',
        progress: null,
        stop: { reader: true },
        ending: null,
      },
    ],
    onStop,
  });
  fireEvent.click(toggle());
  const progress = within(screen.getByRole('region', { name: 'In progress' }));
  fireEvent.click(progress.getByRole('button', { name: 'Stop — fetching letters/001.jpg…' }));
  expect(onStop).toHaveBeenCalledWith({ reader: true });
  fireEvent.click(progress.getByRole('button', { name: 'Stop — bringing over letters' }));
  expect(onStop).toHaveBeenCalledWith({ server: { fill: 2 } });
  expect(progress.getAllByRole('button')).toHaveLength(2);
});

// While Drive's permission has run out the row holds the reconnect, a block of
// stacked lines, with room above and below it rather than touching the row's
// edges; the row without it keeps its one-line height, with nothing added
// above or below its parts, so nothing in it moves.
it("gives the reconnect's lines room above and below, and keeps a one-line row's height", () => {
  const rowOf = () => screen.getByRole('button', { name: 'Activity' }).parentElement!.parentElement!;
  panel({ running: [{ key: 'sync', text: 'backing up what was added…', progress: null, stop: null, ending: null }] });
  const oneLine = rowOf();
  expect(oneLine.style.minHeight).toBe('36px');
  expect(oneLine.style.paddingTop).toBe('0px');
  expect(oneLine.style.paddingBottom).toBe('0px');
  cleanup();

  const offer: Offer = { reconnect: null, said: null, refused: null, consentPage: null, ask: () => undefined };
  panel({ entries: [entry({ ...STOPPED_BOOK, ranOut: true })], reconnect: offer });
  const row = rowOf();
  expect(row.style.minHeight).toBe('36px');
  // The sentence and the button, a line apiece, inside the room the row gives them.
  const lines = screen.getByText(RAN_OUT).parentElement!;
  expect(within(lines).getByRole('button', { name: RECONNECTING })).toBeTruthy();
  const room = lines.parentElement!;
  expect(room.parentElement).toBe(row);
  expect(parseFloat(room.style.paddingTop)).toBeGreaterThan(0);
  expect(parseFloat(room.style.paddingBottom)).toBeGreaterThan(0);
});

/** A freeze of books/vol-1 as the log holds it: stopped by `stopped`, or finished. */
function loggedFreeze(stopped: Refused | null, findings: Finding[] = []) {
  const own = {
    run: 1,
    folder: 'books/vol-1',
    packs: 0,
    entries: 0,
    findings,
    step: null,
    waits: false,
    waiting: [],
    discarded: [],
    displaced: [],
    stop: null,
  };
  const run = (
    stopped === null
      ? { ...own, status: 'done', stopped: null }
      : { ...own, status: 'stopped', stopped }
  ) as Freeze;
  return { id: 7, at: '2026-10-30T09:07:00Z', settled: false, kind: 'freeze' as const, run };
}

const FILE_AND_FOLDER: Finding = {
  path: 'books/vol-1/notes',
  message:
    'nothing was packed, because adding this file would make "books/vol-1/notes" both a ' +
    'file and a folder; rename the file "notes", then pack again',
  reason: 'surfaced',
  surfaced: 'FileAndFolder',
};

/** The rows of the panel's Earlier list, once it is opened. */
function earlierRows(): HTMLElement[] {
  fireEvent.click(toggle());
  return within(screen.getByRole('region', { name: 'Earlier' })).getAllByRole('listitem');
}

// A freeze refused because a file and a folder share a path offers "pack
// again" as a stopped one does, and pressing it asks for that folder's freeze.
it('offers pack again on a refused freeze and on a stopped one', () => {
  const onRetry = vi.fn();
  const refused = entryOf(loggedFreeze(null, [FILE_AND_FOLDER]), false);
  const stopped = entryOf(
    loggedFreeze({ kind: 'storage', message: 'Storage did not answer', reason: null, surfaced: null }),
    false,
  );
  for (const one of [refused, stopped]) {
    panel({ entries: [one], onRetry });
    const [row] = earlierRows();
    fireEvent.click(within(row).getByRole('button', { name: 'pack again' }));
    expect(onRetry).toHaveBeenLastCalledWith(one);
    expect(one.retry).toEqual({ flow: 'freeze', folder: 'books/vol-1' });
    cleanup();
  }
});

// A freeze stopped by an epoch, a format the app does not read, or a lock
// offers no button: the same request meets the same refusal.
it('offers no pack again on a freeze stopped for a kind no second attempt helps', () => {
  for (const kind of ['epoch', 'library_predates_format', 'locked'] as const) {
    const one = entryOf(
      loggedFreeze({ kind, message: 'what remedies this is elsewhere', reason: null, surfaced: null }),
      false,
    );
    panel({ entries: [one] });
    const [row] = earlierRows();
    expect(within(row).queryByRole('button', { name: 'pack again' }), kind).toBeNull();
    cleanup();
  }
});

// While the Library is locked, Unlock stands in for the button.
it('offers Unlock in place of pack again on a refused freeze while locked', () => {
  const ask = vi.fn();
  const refused = entryOf(loggedFreeze(null, [FILE_AND_FOLDER]), true);
  panel({ entries: [refused], locked: { asking: false, said: null, refused: null, ask } });
  expect(screen.getByRole('button', { name: UNLOCK })).toBeTruthy();
  expect(refused.retry).toBeNull();
  expect(screen.queryByRole('button', { name: 'pack again' })).toBeNull();
});
