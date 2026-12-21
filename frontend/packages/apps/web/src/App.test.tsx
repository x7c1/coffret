import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';

import {
  addFiles,
  askToUnlock,
  browseFolders,
  getBeside,
  getFile,
  getFolders,
  getLibrary,
  getLibraryTotals,
  getListing,
  getRemoteHead,
  getWork,
  mapFolder,
  moveEntries,
  peekFile,
  previewDelete,
  previewMove,
  readAhead,
  startDelete,
  stopWork,
  Refusal,
  type Delete,
  type LibraryTotals,
  type ListedFile,
  type Listing,
  type Logged,
  type MovePair,
  type Work,
} from '@coffret/api';

import { App } from './App';
import { COVER_LOADING } from './DetailsPane';
import { parseHash, toHash } from './hash';
import { size, time } from './humanize';
import { ADD } from './packChoice';
import { FORGET_FOLDER, PROSPECTIVE } from './prospective';
import { LOCKED, LOCKED_HEADING, UNLOCK } from './Locked';
import { CHECKING } from './refresh';
import { DROPPED_PAUSES_MS } from './patience';
import { NO_IMAGES } from './sheet';
import { unmappedLine } from './unmapped';

// The server, as the screen reaches it. Everything else the package exports is
// the real thing.
vi.mock('@coffret/api', async (actual) => ({
  ...(await actual<typeof import('@coffret/api')>()),
  addFiles: vi.fn(),
  askToUnlock: vi.fn(),
  browseFolders: vi.fn(),
  getBeside: vi.fn(),
  getFile: vi.fn(),
  // A device that never chose how the explorer is drawn.
  getAppearance: vi.fn(() => Promise.resolve('system')),
  getFilterSettings: vi.fn(() => Promise.resolve({ name: '', recentOn: false, recent: 10 })),
  setFilterSettings: vi.fn((settings: unknown) => Promise.resolve(settings)),
  getFolders: vi.fn(),
  getLibrary: vi.fn(),
  getLibraryTotals: vi.fn(),
  getListing: vi.fn(),
  getRemoteHead: vi.fn(),
  getWork: vi.fn(),
  mapFolder: vi.fn(),
  moveEntries: vi.fn(),
  peekFile: vi.fn(),
  previewDelete: vi.fn(),
  previewMove: vi.fn(),
  readAhead: vi.fn(),
  startDelete: vi.fn(),
  stopWork: vi.fn(),
}));

const IDLE: Work = {
  server: 'one-process',
  library: 'unlocked',
  lock: null,
  catalog: { state: 'caught_up', stopped: null },
  turn: null,
  fill: null,
  sync: null,
  freeze: null,
  delete: null,
  moves: [],
  reconnect: null,
  log: [],
  adds: [],
  findings: [],
};

/** What a Library of five top-level rows comes to, as the server counts it. */
const TOTALS: LibraryTotals = {
  objects: 214,
  files_total: 12_480,
  files_present: 3_210,
  size: 5_480_000_000,
  mtime: '2026-10-28T12:14:00Z',
  size_on_device: 1_620_000_000,
  held_parcels: { count: 3, bytes: 1_400_000_000 },
};

function listing(path: string, over: Partial<Listing> = {}): Listing {
  return {
    path,
    mapped: true,
    held: path === '',
    folders: [],
    files: [],
    folders_on_disk: [],
    empty_mapped_prefixes: [],
    ...over,
  };
}

function page(path: string): ListedFile {
  return {
    name: path.slice(path.lastIndexOf('/') + 1),
    path,
    size: 10,
    mtime: null,
    deposited_at: null,
    state: 'present',
    container: 'one-file',
    reserved: false,
    openable: true,
    content_type: 'image/jpeg',
  };
}

/**
 * A Library of folders and files by folder: each key a folder, each value its
 * children, a name ending in `/` a folder.
 */
function library(tree: Record<string, string[]>): (path: string) => Listing {
  return (path) => {
    const under = (name: string) => (path === '' ? name : `${path}/${name}`);
    const children = tree[path] ?? [];
    return listing(path, {
      held: path === '' || path in tree,
      folders: children
        .filter((name) => name.endsWith('/'))
        .map((name) => ({ name: name.slice(0, -1), path: under(name.slice(0, -1)), mapped: true, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null })),
      files: children.filter((name) => !name.endsWith('/')).map((name) => page(under(name))),
    });
  };
}

/** Every file under `folder`, in reading order: its folders' first, then its own. */
function readingOrder(folder: string): string[] {
  const held = answers(folder);
  return [...held.folders.flatMap((one) => readingOrder(one.path)), ...held.files.map((one) => one.path)];
}

/**
 * The Library each case stands in front of, by folder; `committed` turns it
 * into the one a drop's files landed in and a run carried in.
 */
let answers: (path: string) => Listing = (path) => listing(path);

beforeEach(() => {
  window.history.replaceState(null, '', '#');
  Element.prototype.scrollIntoView = () => undefined;
  vi.mocked(getLibrary).mockResolvedValue({ name: 'main', library_id: '1', provider: 's3' });
  vi.mocked(getLibraryTotals).mockResolvedValue(TOTALS);
  vi.mocked(getFolders).mockResolvedValue({ folders: [] });
  vi.mocked(getRemoteHead).mockResolvedValue({ head: 'same' } as never);
  vi.mocked(getWork).mockResolvedValue(IDLE);
  vi.mocked(getListing).mockImplementation((path: string) => Promise.resolve(answers(path)));
  // The reader's pages: jsdom has no object URLs, and the reader only needs
  // one to put on the image.
  vi.mocked(getFile).mockResolvedValue(new Blob(['page']));
  vi.mocked(peekFile).mockResolvedValue(new Blob(['page']));
  vi.mocked(readAhead).mockResolvedValue(new Blob(['page']));
  // The files either side of a row, in reading order, out of the Library the
  // case stands in front of — as the server reads them out of its catalog.
  vi.mocked(getBeside).mockImplementation((path: string, folder: boolean) => {
    const files = readingOrder('');
    const at = folder
      ? files.findIndex((one) => one.startsWith(`${path}/`))
      : files.indexOf(path) + 1;
    const after = at === -1 ? files.length : at;
    return Promise.resolve({ previous: files[after - (folder ? 1 : 2)] ?? null, next: files[after] ?? null });
  });
  URL.createObjectURL = () => 'blob:page';
  URL.revokeObjectURL = () => undefined;
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

/** The middle of the screen, where the one tree stands once the root is listed. */
function tree() {
  const main = document.querySelector('main');
  if (main === null) {
    throw new Error('the screen draws its middle');
  }
  return within(main as HTMLElement);
}

/** Chooses "New folder…" from a row's menu, names it, and presses Create. */
async function newFolder(row: string, name: string) {
  fireEvent.click(await tree().findByLabelText(`actions for ${row}`));
  fireEvent.click(tree().getByRole('menuitem', { name: 'New folder…' }));
  await nameIt(name);
}

/** Chooses "New folder…" from the header's **+**, for the folder it adds to, and names it. */
async function newFolderHere(name: string) {
  await openNewFolderFromAdd();
  await nameIt(name);
}

/** Opens the header's **+** menu and chooses "New folder…" in it. */
async function openNewFolderFromAdd() {
  fireEvent.click(await within(screen.getByRole('banner')).findByRole('button', { name: 'Add files' }));
  fireEvent.click(await screen.findByRole('menuitem', { name: 'New folder…' }));
}

/** Types `name` into the open dialog and presses Create. */
async function nameIt(name: string) {
  const dialog = await screen.findByRole('dialog', { name: /^New folder in / });
  fireEvent.change(within(dialog).getByLabelText('folder name'), { target: { value: name } });
  await act(async () => {
    fireEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
  });
}

/** A drop carrying files, as a browser hands it over. */
function carrying(...names: string[]) {
  const files = names.map((name) => ({ name, size: 10, lastModified: 0 }) as File);
  return {
    dataTransfer: {
      types: ['Files'],
      files,
      items: files.map((file) => ({
        webkitGetAsEntry: () => ({
          isFile: true,
          isDirectory: false,
          name: file.name,
          file: (onFile: (file: File) => void) => onFile(file),
        }),
      })),
    },
  };
}

describe('starting a Library from the explorer', () => {
  it('refuses a name the Library would refuse, and prepares nothing', async () => {
    answers = (path) => listing(path, path === '' ? { folders_on_disk: ['scans'] } : {});
    render(<App />);
    await openNewFolderFromAdd();

    for (const [typed, said] of [
      ['', 'a folder needs a name'],
      ['comics/Series', 'cannot hold a “/”'],
      ['.coffret', '.coffret'],
      ['scans', 'there is already something called scans here'],
    ]) {
      await nameIt(typed);
      expect((await screen.findByRole('alert')).textContent).toContain(said);
    }
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.body.textContent).not.toContain(PROSPECTIVE);
  });

  it('prepares nothing when the dialog is let go of while the name is still being judged', async () => {
    // Every listing of `comics` — the one asked for to judge the name inside
    // it, and the one the details pane asks for once the new folder takes the
    // focus — is held back until after Cancel.
    const held: (() => void)[] = [];
    vi.mocked(getListing).mockImplementation((path: string) =>
      path === 'comics'
        ? new Promise<Listing>((resolve) => held.push(() => resolve(listing('comics'))))
        : Promise.resolve(answers(path)),
    );
    render(<App />);
    await newFolderHere('comics');
    await newFolder('comics', 'Series');
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await act(async () => {
      held.forEach((answer) => answer());
    });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(tree().queryByTitle('Series')).toBeNull();
  });

  it('prepares a path, and one inside it, and a drop there makes them ordinary folders', async () => {
    let committed = false;
    answers = (path) =>
      committed
        ? library({ '': ['comics/'], comics: ['Series/'], 'comics/Series': ['vol-1.jpg'] })(path)
        : listing(path);
    vi.mocked(addFiles).mockImplementation(() => {
      committed = true;
      return Promise.resolve({ written: ['comics/Series/vol-1.jpg'], refused: [] });
    });
    render(<App />);

    // An empty Library has no row; the header's + "New folder…" prepares one
    // under the root.
    await newFolderHere('comics');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(tree().getByTitle('comics').textContent).toContain('not in Library');
    // Nothing was sent for it.
    expect(addFiles).not.toHaveBeenCalled();

    // A path inside it, from its row, which opens it to show the new row.
    await newFolder('comics', 'Series');
    expect(await tree().findByTitle('Series')).toBeTruthy();
    expect(tree().getAllByTitle(PROSPECTIVE)).toHaveLength(2);

    // A drop on its row is confirmed like any other, with both levels marked new.
    fireEvent.dragEnter(screen.getByRole('tree'), { dataTransfer: { types: ['Files'] } });
    fireEvent.dragOver(tree().getByTitle('Series'));
    fireEvent.drop(screen.getByRole('tree'), carrying('vol-1.jpg'));
    const confirm = await screen.findByRole('dialog');
    expect(within(confirm).getByRole('heading').textContent).toBe('Add to comics/Series');
    expect(confirm.textContent).toContain('comics and Series are new');
    await act(async () => {
      fireEvent.click(within(confirm).getByRole('button', { name: ADD }));
    });
    await waitFor(() => expect(addFiles).toHaveBeenCalledTimes(1));
    expect(vi.mocked(addFiles).mock.calls[0][0]).toBe('comics/Series');

    // Read again, the Library names both, and the marks go; the folder added
    // to was opened by the add, and shows the file.
    await waitFor(() => expect(document.body.textContent).not.toContain('not in Library'));
    expect(tree().getByLabelText('collapse Series')).toBeTruthy();
    expect(await tree().findByTitle('vol-1.jpg')).toBeTruthy();
  });

  // EP-9: a top-level folder this device maps with nothing under it is drawn,
  // marked, and takes "New folder…".
  it('draws an empty mapped top-level folder as a place to drop into', async () => {
    answers = (path) =>
      path === ''
        ? listing('', {
            mapped: false,
            folders: [{ name: 'albums', path: 'albums', mapped: false, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null }],
            empty_mapped_prefixes: ['comics'],
          })
        : listing(path);
    vi.mocked(getFolders).mockResolvedValue({ folders: ['albums'] });
    render(<App />);

    await waitFor(() => expect(tree().getByTitle('comics').textContent).toContain('not in Library'));
    expect(tree().getByTitle('albums').textContent).not.toContain('not in Library');
    // The root is not mapped, and a root of folders keeps the banner back; no
    // path can be prepared right under it.
    expect(screen.queryByText('Choose a folder…')).toBeNull();
    expect(tree().queryByRole('button', { name: 'New folder…' })).toBeNull();
    await newFolder('comics', 'Series');
    expect(await tree().findByTitle('Series')).toBeTruthy();
  });
});

// EP-9: adding needs a folder on this device for the destination's top-level
// folder or for the whole Library; where neither is chosen it is asked for
// first, inside the flow, and the confirmation follows.
describe('adding where no folder on this device is chosen', () => {
  it('asks for one first, records it, and goes on to the confirmation', async () => {
    let chosen = false;
    answers = (path) => {
      const mapped = chosen;
      const of = library({ '': ['books/'], books: ['old.jpg'] })(path);
      return {
        ...of,
        mapped,
        folders: of.folders.map((one) => ({ ...one, mapped })),
      };
    };
    vi.mocked(browseFolders).mockResolvedValue({ path: '/home/someone', parent: '/home', folders: [] });
    vi.mocked(mapFolder).mockImplementation(() => {
      chosen = true;
      return Promise.resolve({
        prefix: 'books',
        local_root: '/home/someone/books',
        replaced: null,
        marker: 'written',
        message: 'books is kept in /home/someone/books',
      });
    });
    render(<App />);

    expect(await tree().findByTitle('books')).toBeTruthy();
    expect(tree().getByTitle('books').textContent).toContain('no folder chosen');
    fireEvent.dragEnter(screen.getByRole('tree'), { dataTransfer: { types: ['Files'] } });
    fireEvent.dragOver(tree().getByTitle('books'));
    fireEvent.drop(screen.getByRole('tree'), carrying('new.jpg'));

    const step = await screen.findByRole('dialog', { name: 'Choose a folder on this device for “books”' });
    expect(step.textContent).toContain('everything under “books” uses it');
    expect(step.textContent).not.toMatch(/\bmap/i);
    fireEvent.change(within(step).getByLabelText('Folder on this device'), {
      target: { value: '/home/someone/books' },
    });
    await act(async () => {
      fireEvent.click(within(step).getByRole('button', { name: 'Use this folder' }));
    });
    expect(mapFolder).toHaveBeenCalledWith('/home/someone/books', 'books');

    const confirm = await screen.findByRole('dialog', { name: 'Add to books' });
    expect(confirm.textContent).toContain('new.jpg');
    expect(addFiles).not.toHaveBeenCalled();
  });

  it('adds nothing, and asks nothing more, where the step is cancelled', async () => {
    answers = (path) => {
      const of = library({ '': ['books/'], books: ['old.jpg'] })(path);
      return { ...of, mapped: false, folders: of.folders.map((one) => ({ ...one, mapped: false })) };
    };
    render(<App />);
    expect(await tree().findByTitle('books')).toBeTruthy();
    fireEvent.dragEnter(screen.getByRole('tree'), { dataTransfer: { types: ['Files'] } });
    fireEvent.dragOver(tree().getByTitle('books'));
    fireEvent.drop(screen.getByRole('tree'), carrying('new.jpg'));
    const step = await screen.findByRole('dialog', { name: /^Choose a folder on this device/ });
    fireEvent.click(within(step).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(mapFolder).not.toHaveBeenCalled();
    expect(addFiles).not.toHaveBeenCalled();
  });
});

// After Add the new rows are on the tree at once, in the uploading state,
// before the request has answered.
it('draws the files being added as rows at once', async () => {
  answers = library({ '': ['albums/'], albums: ['old.jpg'] });
  let landed: (value: { written: string[]; refused: never[] }) => void = () => undefined;
  vi.mocked(addFiles).mockImplementation(
    () =>
      new Promise((resolve) => {
        landed = resolve;
      }),
  );
  render(<App />);
  expect(await tree().findByTitle('albums')).toBeTruthy();
  fireEvent.dragEnter(screen.getByRole('tree'), { dataTransfer: { types: ['Files'] } });
  fireEvent.dragOver(tree().getByTitle('albums'));
  fireEvent.drop(screen.getByRole('tree'), carrying('new.jpg'));
  const confirm = await screen.findByRole('dialog', { name: 'Add to albums' });
  await act(async () => {
    fireEvent.click(within(confirm).getByRole('button', { name: ADD }));
  });
  // Opened down to, and drawn as being added while nothing has answered.
  const row = await tree().findByTitle('new.jpg');
  expect(within(row).getByRole('img').getAttribute('aria-label')).toMatch(/being added/);
  await act(async () => {
    landed({ written: ['albums/new.jpg'], refused: [] });
  });
});

// A mistyped prepared path is let go of from its own row, with the paths
// prepared under it, and the server hears nothing of it.
it('forgets a prepared path and the ones under it, and asks nothing', async () => {
  answers = (path) => listing(path);
  render(<App />);
  // The + makes `books` beside `comics` at the root before `Series` is made
  // inside `comics` from its row.
  await newFolderHere('comics');
  // The new folder takes the focus; letting go of it brings the + back to the root.
  fireEvent.keyDown(screen.getByRole('tree'), { key: 'Escape' });
  await newFolderHere('books');
  await newFolder('comics', 'Series');
  expect(await tree().findByTitle('Series')).toBeTruthy();

  const asked = [
    vi.mocked(getListing).mock.calls.length,
    vi.mocked(getFolders).mock.calls.length,
    vi.mocked(getWork).mock.calls.length,
  ];
  fireEvent.click(tree().getByLabelText('actions for comics'));
  fireEvent.click(tree().getByRole('menuitem', { name: FORGET_FOLDER }));

  expect(tree().queryByTitle('comics')).toBeNull();
  expect(tree().queryByTitle('Series')).toBeNull();
  // The others prepared are left as they were.
  expect(tree().getByTitle('books').textContent).toContain('not in Library');
  expect([
    vi.mocked(getListing).mock.calls.length,
    vi.mocked(getFolders).mock.calls.length,
    vi.mocked(getWork).mock.calls.length,
  ]).toEqual(asked);
  expect(addFiles).not.toHaveBeenCalled();
});

// Forgetting the folder the focus is in, or one above it, leaves the screen in
// the folder the forgotten path was prepared in.
it('moves the screen out of a prepared path forgotten under it', async () => {
  answers = (path) => listing(path);
  render(<App />);
  await newFolderHere('comics');
  await newFolder('comics', 'Series');
  fireEvent.click(await tree().findByTitle('Series'));
  await waitFor(() => expect(shownFolder()).toBe('comics'));

  fireEvent.click(tree().getByLabelText('actions for comics'));
  fireEvent.click(tree().getByRole('menuitem', { name: FORGET_FOLDER }));

  await waitFor(() => expect(shownFolder()).toBe(''));
  expect(tree().queryByTitle('comics')).toBeNull();
});

// Walking the tree moves the URL to the folder the focus is in, without a
// history entry for each row the keys pass; opening a folder adds one, and
// shows its cover with the focus left on it and the folder left closed.
it('follows the focus in the URL, and opens a folder on its cover and in the tree', async () => {
  answers = library({ '': ['comics/'], comics: ['Series/'], 'comics/Series': ['001.jpg', '002.jpg'] });
  vi.mocked(getFolders).mockResolvedValue({ folders: ['comics', 'comics/Series'] });
  render(<App />);
  await tree().findByTitle('comics');
  const area = screen.getByRole('tree');
  const before = window.history.length;

  fireEvent.keyDown(area, { key: 'ArrowDown' });
  fireEvent.keyDown(area, { key: 'ArrowRight' });
  await waitFor(() => expect(shownFolder()).toBe('comics'));
  await tree().findByTitle('Series');
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  // A closed folder's rows are not on show, so the folder it stands in is the
  // one the URL names.
  expect(shownFolder()).toBe('comics');
  expect(window.history.length).toBe(before);

  fireEvent.keyDown(area, { key: 'Enter' });
  await waitFor(() => expect(parseHash(window.location.hash).cover).toBe('comics/Series'));
  const reader = within(await screen.findByRole('region', { name: 'Reader' }));
  expect(await reader.findByAltText('cover of Series')).toBeTruthy();
  expect(reader.getByText(`Folder · 2 items · ${size(0)}`)).toBeTruthy();
  // The focus stays on the folder, and the folder is open too, so `↓` goes on
  // into its pages with the sheet following.
  expect(tree().getByTitle('Series').getAttribute('aria-selected')).toBe('true');
  expect(tree().getByLabelText('collapse Series')).toBeTruthy();
  await tree().findByTitle('001.jpg');
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  await waitFor(() => expect(parseHash(window.location.hash).open).toBe('comics/Series/001.jpg'));
  expect(tree().getByTitle('001.jpg').getAttribute('aria-selected')).toBe('true');
});

// The sheet follows the tree's focus: walking the page rows of an open book
// is paging, and the history keeps one entry for the whole of it.
it('shows what the focus moves to while the sheet is open', async () => {
  const base = library({ '': ['comics/'], comics: ['Series/', 'notes.txt'], 'comics/Series': ['001.jpg', '002.jpg'] });
  answers = (path) => {
    const one = base(path);
    return {
      ...one,
      files: one.files.map((file) => (file.name === 'notes.txt' ? { ...file, openable: false } : file)),
    };
  };
  vi.mocked(getFolders).mockResolvedValue({ folders: ['comics', 'comics/Series'] });
  window.history.replaceState(null, '', '#path=comics&cover=comics/Series');
  render(<App />);
  const reader = within(await screen.findByRole('region', { name: 'Reader' }));
  expect(await reader.findByAltText('cover of Series')).toBeTruthy();
  expect(reader.getByLabelText('position').textContent).toBe('1 / 2');
  const area = screen.getByRole('tree');
  area.focus();
  const before = window.history.length;

  // `→` is the tree's: it opens the folder, and the sheet stays on it.
  fireEvent.keyDown(area, { key: 'ArrowRight' });
  await tree().findByTitle('001.jpg');
  expect(reader.getByAltText('cover of Series')).toBeTruthy();

  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await reader.findByAltText('001.jpg')).toBeTruthy();
  expect(reader.getByLabelText('position').textContent).toBe('1 / 2');
  expect(parseHash(window.location.hash)).toEqual({ folder: 'comics/Series', open: 'comics/Series/001.jpg' });

  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await reader.findByAltText('002.jpg')).toBeTruthy();
  expect(reader.queryByAltText('001.jpg')).toBeNull();
  expect(reader.getByLabelText('position').textContent).toBe('2 / 2');

  // Off the end of the book, onto a file of the folder above that the reader
  // cannot draw: the sheet says so, and counts it among its own siblings.
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await reader.findByText('preview of this format is not supported yet')).toBeTruthy();
  expect(reader.getByLabelText('position').textContent).toBe('2 / 2');
  expect(window.history.length).toBe(before);

  // Escape closes it, and the focus stays where the reading stopped.
  fireEvent.keyDown(window, { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('region', { name: 'Reader' })).toBeNull());
  expect(parseHash(window.location.hash)).toEqual({ folder: 'comics', open: null });
  expect(tree().getByTitle('notes.txt').getAttribute('aria-selected')).toBe('true');
});

// A click on the page being read leaves the focus on the page's body, and
// the arrows still read on; `Escape` there closes the sheet and nothing else.
it('reads on with the arrows after a click on the picture, and closes on Escape', async () => {
  answers = library({ '': ['comics/'], comics: ['Series/'], 'comics/Series': ['001.jpg', '002.jpg', '003.jpg'] });
  window.history.replaceState(null, '', '#path=comics/Series&open=comics/Series/001.jpg');
  render(<App />);
  const reader = within(await screen.findByRole('region', { name: 'Reader' }));
  const picture = await reader.findByAltText('001.jpg');
  await tree().findByTitle('002.jpg');
  const area = screen.getByRole('tree');
  area.focus();
  fireEvent.click(picture);
  area.blur();
  expect(document.activeElement).toBe(document.body);
  // The click turns no page.
  expect(parseHash(window.location.hash).open).toBe('comics/Series/001.jpg');

  fireEvent.keyDown(document.body, { key: 'ArrowDown' });
  expect(await reader.findByAltText('002.jpg')).toBeTruthy();
  expect(parseHash(window.location.hash).open).toBe('comics/Series/002.jpg');
  expect(document.activeElement).toBe(area);

  area.blur();
  fireEvent.keyDown(document.body, { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('region', { name: 'Reader' })).toBeNull());
  expect(tree().getByTitle('002.jpg').getAttribute('aria-selected')).toBe('true');
  expect(within(screen.getByRole('banner')).getByTestId('location').textContent).toBe('comics / Series / 002.jpg');
});

// With the sheet open, ↓ reads on: off the end of one folder into the first
// file of the next, which the server names since the tree has not opened it,
// and the folder is opened, the one read out of closed behind it. Near the
// end the reader has read the next folder's first pages ahead, without reading
// them — reading is what sets a folder coming — and once the focus is there
// they are read.
it('reads on from the end of one folder into the next with the sheet open', async () => {
  const base = library({
    '': ['series/'],
    series: ['vol-1/', 'vol-2/', 'notes.txt'],
    'series/vol-1': ['001.jpg', '002.jpg'],
    'series/vol-2': ['001.jpg', '002.jpg'],
  });
  answers = (path) => {
    const one = base(path);
    return {
      ...one,
      files: one.files.map((file) => (file.name === 'notes.txt' ? { ...file, openable: false } : file)),
    };
  };
  window.history.replaceState(null, '', '#path=series/vol-1&open=series/vol-1/002.jpg');
  render(<App />);
  const reader = within(await screen.findByRole('region', { name: 'Reader' }));
  expect(await reader.findByAltText('002.jpg')).toBeTruthy();
  await waitFor(() => expect(readAhead).toHaveBeenCalledWith('series/vol-2/001.jpg', expect.anything()));
  expect(getFile).not.toHaveBeenCalledWith('series/vol-2/001.jpg');
  expect(tree().getByLabelText('expand vol-2')).toBeTruthy();
  const area = screen.getByRole('tree');
  area.focus();
  const before = window.history.length;

  fireEvent.keyDown(area, { key: 'ArrowDown' });
  await waitFor(() => expect(parseHash(window.location.hash).open).toBe('series/vol-2/001.jpg'));
  expect(getBeside).toHaveBeenCalledWith('series/vol-1/002.jpg', false);
  expect(await tree().findByLabelText('collapse vol-2')).toBeTruthy();
  expect(tree().getByLabelText('expand vol-1')).toBeTruthy();
  expect(tree().getByLabelText('collapse series')).toBeTruthy();
  await waitFor(() => expect(reader.getByLabelText('position').textContent).toBe('1 / 2'));
  expect(reader.getByRole('heading', { name: '001.jpg' })).toBeTruthy();
  await waitFor(() => expect(getFile).toHaveBeenCalledWith('series/vol-2/001.jpg'));
  expect(window.history.length).toBe(before);

  // Back up: `vol-1` is closed now, so the server names its last file, and
  // `vol-2` is closed behind the focus in turn.
  fireEvent.keyDown(area, { key: 'ArrowUp' });
  await waitFor(() => expect(parseHash(window.location.hash).open).toBe('series/vol-1/002.jpg'));
  expect(getBeside).toHaveBeenCalledWith('series/vol-2/001.jpg', false);
  expect(await tree().findByLabelText('expand vol-2')).toBeTruthy();
  expect(tree().getByLabelText('collapse vol-1')).toBeTruthy();

  // On to the end: off the last folder onto a file of the one above it that
  // the reader cannot show, which it says, and no further.
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  await waitFor(() => expect(parseHash(window.location.hash).open).toBe('series/vol-2/001.jpg'));
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  await waitFor(() => expect(parseHash(window.location.hash).open).toBe('series/vol-2/002.jpg'));
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await reader.findByText('preview of this format is not supported yet')).toBeTruthy();
  expect(tree().getByLabelText('expand vol-2')).toBeTruthy();
  expect(parseHash(window.location.hash).open).toBe('series/notes.txt');
  expect(reader.getByLabelText('position').textContent).toBe('3 / 3');
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(parseHash(window.location.hash).open).toBe('series/notes.txt');
});

// At the start of the Library there is no file before the first, so ↑ goes
// to the folder row drawn above it, and at the first row drawn it does
// nothing; it does not wrap.
it('reads back off the first file of the Library onto the folder above it, and no further', async () => {
  answers = library({ '': ['vol-1/', 'vol-2/'], 'vol-1': ['001.jpg'], 'vol-2': ['001.jpg'] });
  window.history.replaceState(null, '', '#path=vol-1&open=vol-1/001.jpg');
  render(<App />);
  const reader = within(await screen.findByRole('region', { name: 'Reader' }));
  expect(await reader.findByAltText('001.jpg')).toBeTruthy();
  const area = screen.getByRole('tree');
  area.focus();
  fireEvent.keyDown(area, { key: 'ArrowUp' });
  // Nothing above it is closed, so the rows answer: the folder it stands in.
  await waitFor(() => expect(parseHash(window.location.hash).cover).toBe('vol-1'));
  expect(getBeside).not.toHaveBeenCalledWith('vol-1/001.jpg', false);
  expect(tree().getByTitle('vol-1').getAttribute('aria-selected')).toBe('true');
  fireEvent.keyDown(area, { key: 'ArrowUp' });
  await act(async () => undefined);
  expect(parseHash(window.location.hash).cover).toBe('vol-1');
  expect(getBeside).not.toHaveBeenCalledWith('vol-1', true);
});

// The header over the tree: the Library's name, and where the focus stands,
// moving with the tree's focus as the details pane does; and its + opens over
// the folder the focus is in.
it('names the Library in the header, and the location follows the focus', async () => {
  answers = library({ '': ['comics/'], comics: ['Series/'], 'comics/Series': ['001.jpg'] });
  render(<App />);
  await tree().findByTitle('comics');
  const header = within(screen.getByRole('banner'));
  await waitFor(() => expect(header.getByTestId('library').textContent).toBe('main'));
  const location = () => header.getByTestId('location').textContent;
  expect(location()).toBe('Library');
  const area = screen.getByRole('tree');
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(location()).toBe('comics');
  fireEvent.keyDown(area, { key: 'ArrowRight' });
  await tree().findByTitle('Series');
  fireEvent.keyDown(area, { key: 'ArrowRight' });
  fireEvent.keyDown(area, { key: 'ArrowRight' });
  await tree().findByTitle('001.jpg');
  fireEvent.keyDown(area, { key: 'ArrowRight' });
  expect(location()).toBe('comics / Series / 001.jpg');
  expect(header.getByRole('button', { name: 'Add files' }).getAttribute('title')).toBe(
    'Add to comics/Series',
  );
  // Nothing of the Library's name is left in the Activity panel's row.
  expect(within(document.querySelector('footer') as HTMLElement).queryByText('main')).toBeNull();
});

// `Escape` closes the folder the focus stands in and moves the focus to it,
// and from a top-level closed folder lets go of the focus; with nothing
// focused the header's **+** is about the Library root, and its "New folder…"
// makes the folder there.
it('makes a folder at the Library root from the + once the focus is let go of', async () => {
  answers = library({ '': ['comics/'], comics: ['Series/'], 'comics/Series': ['001.jpg'] });
  render(<App />);
  await tree().findByTitle('comics');
  const area = screen.getByRole('tree');
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  fireEvent.keyDown(area, { key: 'ArrowRight' });
  await tree().findByTitle('Series');
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  const location = () => within(screen.getByRole('banner')).getByTestId('location').textContent;
  expect(location()).toBe('comics / Series');
  fireEvent.keyDown(area, { key: 'Escape' });
  expect(location()).toBe('comics');
  fireEvent.keyDown(area, { key: 'Escape' });
  expect(location()).toBe('Library');
  await openNewFolderFromAdd();
  expect(await screen.findByRole('dialog', { name: 'New folder in the Library' })).toBeTruthy();
  await nameIt('books');
  // The new folder takes the focus where it was made: at the root.
  await waitFor(() => expect(location()).toBe('books'));
});

// A click on the empty space below the rows lets go of the focus too.
it('lets go of the focus on a click below the rows', async () => {
  answers = library({ '': ['comics/'], comics: ['1.jpg'] });
  render(<App />);
  fireEvent.click(await tree().findByTitle('comics'));
  const location = () => within(screen.getByRole('banner')).getByTestId('location').textContent;
  expect(location()).toBe('comics');
  fireEvent.click(screen.getByRole('tree'));
  expect(location()).toBe('Library');
});

// The details pane follows the focused row, says what it is in words that fit
// any file, and opens what `Enter` opens.
it('describes the focused row in the details pane, and opens it from there', async () => {
  const base = library({
    '': ['comics/', 'papers/'],
    comics: ['Series/'],
    'comics/Series': ['001.jpg', '002.jpg'],
    papers: ['manual.pdf'],
  });
  // What the Library says of everything below `comics`: its bytes, and when
  // the newest file anywhere in it was modified.
  const modified = '2026-03-04T05:06:00Z';
  answers = (path) => {
    const one = base(path);
    return {
      ...one,
      folders: one.folders.map((folder) =>
        folder.path === 'comics' ? { ...folder, size: 5_000_000, mtime: modified } : folder,
      ),
    };
  };
  render(<App />);
  await tree().findByTitle('comics');
  const area = screen.getByRole('tree');
  const pane = within(screen.getByRole('complementary', { name: 'Details' }));
  expect(await pane.findByRole('heading', { name: 'main' })).toBeTruthy();

  // A folder holding a folder and no images: its items, and no Open.
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await pane.findByRole('heading', { name: 'comics' })).toBeTruthy();
  await waitFor(() => expect(definition(pane, 'Items')).toBe('1'));
  expect(definition(pane, 'Kind')).toBe('Folder');
  expect(definition(pane, 'Size')).toBe(size(5_000_000));
  expect(definition(pane, 'Modified')).toBe(time(modified));
  expect(definition(pane, 'On this device')).toBe('0 of 1 file');
  expect(pane.queryByRole('button', { name: 'Open' })).toBeNull();
  // `Enter` on it opens the sheet all the same, which says it holds no image.
  fireEvent.keyDown(area, { key: 'Enter' });
  const reader = within(await screen.findByRole('region', { name: 'Reader' }));
  expect(await reader.findByText(NO_IMAGES)).toBeTruthy();
  expect(screen.queryByText(/holds nothing the reader can show/)).toBeNull();
  fireEvent.keyDown(area, { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('region', { name: 'Reader' })).toBeNull());

  // `Enter` opened it in the tree too: a folder of pages inside, closed —
  // its cover, peeked and never fetched, and Open.
  await tree().findByTitle('Series');
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await pane.findByRole('heading', { name: 'Series' })).toBeTruthy();
  await waitFor(() => expect(peekFile).toHaveBeenCalledWith('comics/Series/001.jpg', expect.anything()));
  expect(getFile).not.toHaveBeenCalled();
  fireEvent.click(await pane.findByRole('button', { name: 'Open' }));
  await waitFor(() =>
    expect(parseHash(window.location.hash)).toEqual({
      folder: 'comics',
      open: null,
      cover: 'comics/Series',
    }),
  );
  // And hands the focus to the tree, whose keys the sheet follows.
  expect(document.activeElement).toBe(area);
});

// LA-33: a folder whose cover this device does not have shows it all the
// same: the cover is read ahead — that one image, and none of the folder set
// coming — and while it is on its way the pane says it is loading rather than
// drawing the folder as having none.
it('reads ahead the cover of a folder this device does not have, and says it is loading', async () => {
  const base = library({ '': ['Series/'], Series: ['001.jpg', '002.jpg'] });
  answers = (path) => {
    const one = base(path);
    return { ...one, files: one.files.map((file) => ({ ...file, state: 'remote' })) };
  };
  let land: (blob: Blob) => void = () => undefined;
  vi.mocked(readAhead).mockImplementation(() => new Promise<Blob>((resolve) => (land = resolve)));
  render(<App />);
  await tree().findByTitle('Series');
  const area = screen.getByRole('tree');
  const pane = within(screen.getByRole('complementary', { name: 'Details' }));

  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await pane.findByRole('heading', { name: 'Series' })).toBeTruthy();
  expect(await pane.findByText(COVER_LOADING)).toBeTruthy();
  expect(readAhead).toHaveBeenCalledWith('Series/001.jpg', expect.anything());
  expect(peekFile).not.toHaveBeenCalled();
  expect(getFile).not.toHaveBeenCalled();

  const asked = () => vi.mocked(getListing).mock.calls.filter(([path]) => path === 'Series').length;
  const before = asked();
  const worked = vi.mocked(getWork).mock.calls.length;
  act(() => land(new Blob(['cover'])));
  await waitFor(() => expect(pane.queryByText(COVER_LOADING)).toBeNull());
  expect(document.querySelector('.details img')?.getAttribute('src')).toBe('blob:page');
  expect(getFile).not.toHaveBeenCalled();
  // The cover is on this device now, so the listing saying it is not is
  // asked again.
  await waitFor(() => expect(asked()).toBeGreaterThan(before));
  // And what its fetch found is in the work answer's findings, which nothing
  // else would ask for with the sheet shut and no run under way.
  await waitFor(() => expect(vi.mocked(getWork).mock.calls.length).toBeGreaterThan(worked));
});

// Rows selected together with modifier keys are what the details pane
// describes — the same rows the tree tints — and its `Delete <n> items…` asks
// the same question the actions menu does, for all of them in one deletion.
it('describes the rows selected together, and deletes them from the details pane', async () => {
  answers = library({ '': ['comics/', 'papers/', 'cover.jpg'], comics: ['1.jpg'], papers: ['manual.pdf'] });
  vi.mocked(previewDelete).mockResolvedValue({
    folders: ['comics', 'papers'],
    paths: ['cover.jpg'],
    entries: 3,
    bytes: 30,
    removed: 2,
    rebuilt: 1,
    rebuild_read: 2_000_000,
    rebuild_written: 1_000_000,
    missing: [],
    after_current: false,
  });
  render(<App />);
  fireEvent.click(await tree().findByTitle('comics'));
  fireEvent.click(tree().getByTitle('cover.jpg'), { shiftKey: true });

  const pane = within(screen.getByRole('complementary', { name: 'Details' }));
  expect(await pane.findByRole('heading', { name: '3 items selected' })).toBeTruthy();
  fireEvent.click(pane.getByRole('button', { name: 'Delete 3 items…' }));
  const asked = await screen.findByRole('dialog', { name: 'Delete 3 items?' });
  expect(vi.mocked(previewDelete)).toHaveBeenCalledWith({ folders: ['comics', 'papers'], paths: ['cover.jpg'] });
  expect(asked.textContent).toContain('1 Pack holding other files will be rebuilt');
  expect(document.activeElement?.textContent).toBe('Cancel');
  fireEvent.click(within(asked).getByRole('button', { name: 'Cancel' }));
  expect(startDelete).not.toHaveBeenCalled();

  // A plain click drops the selection, and the pane describes one row again.
  fireEvent.click(tree().getByTitle('papers'));
  expect(await pane.findByRole('heading', { name: 'papers' })).toBeTruthy();
});

// A folder created with "New folder…" takes the focus, so the next drop or
// "New folder…" is about it.
it('focuses the folder "New folder…" creates', async () => {
  answers = (path) => listing(path);
  render(<App />);
  await newFolderHere('comics');
  await waitFor(() => expect(tree().getByTitle('comics').getAttribute('aria-selected')).toBe('true'));
  await newFolder('comics', 'Series');
  await waitFor(() => expect(tree().getByTitle('Series').getAttribute('aria-selected')).toBe('true'));
  expect(tree().getByTitle('comics').getAttribute('aria-selected')).toBe('false');
});

// The sheet opens only on a row the reader can show: on a file it cannot,
// the pane offers no Open, and `Enter` leaves the sheet shut and says why.
it('opens no sheet on a file the reader cannot show, and says why', async () => {
  const base = library({ '': ['papers/'], papers: ['manual.pdf'] });
  answers = (path) => {
    const one = base(path);
    return { ...one, files: one.files.map((file) => ({ ...file, openable: false })) };
  };
  render(<App />);
  await tree().findByTitle('papers');
  const area = screen.getByRole('tree');
  const pane = within(screen.getByRole('complementary', { name: 'Details' }));
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  fireEvent.keyDown(area, { key: 'ArrowRight' });
  await tree().findByTitle('manual.pdf');
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await pane.findByRole('heading', { name: 'manual.pdf' })).toBeTruthy();
  expect(pane.queryByRole('button', { name: 'Open' })).toBeNull();

  fireEvent.keyDown(area, { key: 'Enter' });
  expect(await screen.findByText('manual.pdf — preview of this format is not supported yet')).toBeTruthy();
  expect(screen.queryByRole('region', { name: 'Reader' })).toBeNull();
  expect(parseHash(window.location.hash)).toEqual({ folder: 'papers', open: null });
});

// With the sheet already open, it follows the focus onto a file it cannot
// draw, and says so in itself rather than closing.
it('follows the focus onto a file it cannot draw while the sheet is open', async () => {
  const base = library({ '': ['papers/'], papers: ['001.jpg', 'manual.pdf'] });
  answers = (path) => {
    const one = base(path);
    return {
      ...one,
      files: one.files.map((file) => (file.name === 'manual.pdf' ? { ...file, openable: false } : file)),
    };
  };
  window.history.replaceState(null, '', '#path=papers&open=papers/001.jpg');
  render(<App />);
  const reader = within(await screen.findByRole('region', { name: 'Reader' }));
  expect(await reader.findByAltText('001.jpg')).toBeTruthy();
  const area = screen.getByRole('tree');
  area.focus();
  fireEvent.keyDown(area, { key: 'ArrowDown' });
  expect(await reader.findByText('preview of this format is not supported yet')).toBeTruthy();
  expect(parseHash(window.location.hash)).toEqual({ folder: 'papers', open: 'papers/manual.pdf' });
  expect(screen.queryByText('manual.pdf — preview of this format is not supported yet')).toBeNull();
});

// A focused folder whose listing was refused does not count its items as
// still coming.
it('says no item count for a focused folder whose listing was refused', async () => {
  answers = library({ '': ['comics/'], comics: ['001.jpg'] });
  vi.mocked(getListing).mockImplementation((path: string) =>
    path === 'comics' ? Promise.reject(new Error('refused')) : Promise.resolve(answers(path)),
  );
  render(<App />);
  await tree().findByTitle('comics');
  const pane = within(screen.getByRole('complementary', { name: 'Details' }));
  fireEvent.keyDown(screen.getByRole('tree'), { key: 'ArrowDown' });
  expect(await pane.findByRole('heading', { name: 'comics' })).toBeTruthy();
  await waitFor(() => expect(definition(pane, 'Items')).toBe('—'));
  expect(pane.queryByRole('button', { name: 'Open' })).toBeNull();
});

/** What the details pane says against one fact's name. */
function definition(pane: ReturnType<typeof within>, name: string): string | null {
  const term = pane.getByText(name, { selector: 'dt' });
  return term.nextElementSibling?.textContent ?? null;
}

/** A deletion of `folder` that ended, every file of it removed. */
function deletionOf(folder: string): Delete {
  return {
    run: 1,
    folders: [folder],
    paths: [],
    entries: 3,
    bytes: 30,
    removed: 3,
    rebuilt: 0,
    rebuild_read: 0,
    rebuild_written: 0,
    refused: [],
    missing: [],
    findings: [],
    step: null,
    waits: false,
    waiting: 0,
    status: 'done',
    stopped: null,
  };
}

/**
 * Deletes the folder `name` from its row of the tree. The Library becomes `after`
 * — the tree's answer and the listings — once the deletion is armed, and the
 * next work answer says it ended.
 *
 * Answers with the folder the screen was on as Delete was pressed: the menu
 * focuses the row it was opened on, which moves the screen to the folder that
 * row stands in.
 */
async function deleteFromTree(name: string, folder: string, after: () => void): Promise<string> {
  vi.mocked(previewDelete).mockResolvedValue({
    folders: [folder],
    paths: [],
    entries: 3,
    bytes: 30,
    removed: 3,
    rebuilt: 0,
    rebuild_read: 0,
    rebuild_written: 0,
    missing: [],
    after_current: false,
  });
  vi.mocked(startDelete).mockImplementation(() => {
    after();
    // The server logs the deletion as it publishes its end (spec: LA-12).
    const ended = deletionOf(folder);
    vi.mocked(getWork).mockResolvedValue({
      ...IDLE,
      delete: ended,
      log: [{ id: 1, at: new Date().toISOString(), settled: false, kind: 'delete', run: ended }],
    });
    return Promise.resolve(IDLE);
  });
  fireEvent.click(await tree().findByLabelText(`actions for ${name}`));
  fireEvent.click(tree().getByRole('menuitem', { name: 'Delete…' }));
  const asked = await screen.findByRole('dialog');
  const on = shownFolder();
  await act(async () => {
    fireEvent.click(within(asked).getByRole('button', { name: 'Delete' }));
  });
  return on;
}

/** What the Activity panel's row says. */
function activitySaid(): string {
  return screen.getByRole('contentinfo', { name: 'Activity' }).textContent ?? '';
}

/** The folder the screen is on, as the URL says it. */
function shownFolder(): string {
  return parseHash(window.location.hash).folder;
}

/** How many times the listing of the Library root was asked for. */
function rootAsked(): number {
  return vi.mocked(getListing).mock.calls.filter(([path]) => path === '').length;
}

// A book whose pages are image files, dropped as a Pack, is a stranded folder
// until its freeze commits: the Library has never named it. When the commit
// lands, the Library's folders may name it before the listing it stands in is
// answered again, and for that moment no row stands for it. That is not a
// folder gone: it stays open, its listing is asked again, and its rows say
// what the commit made of them.
it('keeps a stranded book open across its commit, and asks for its rows again', async () => {
  const book = 'comics/book';
  const name = 'page-0000.jpg';
  const freeze = (status: 'freezing' | 'done', packs: number): Work['freeze'] => ({
    run: 1,
    folder: book,
    packs,
    entries: packs,
    findings: [],
    step: null,
    waits: false,
    waiting: [],
    discarded: [],
    displaced: [],
    status,
    stopped: null,
  });
  const comicsFolder = { name: 'comics', path: 'comics', mapped: true, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null };
  const bookFolder = { name: 'book', path: book, mapped: true, present_throughout: true, files_total: 1, files_present: 1, size: 10, mtime: null };
  let committed = false;
  // The listing the book stands in, held back after the commit until the
  // Library's folders have answered.
  let releaseComics: (() => void) | null = null;
  answers = (path) => {
    if (path === '') {
      return listing('', { folders: [comicsFolder] });
    }
    if (path === 'comics') {
      return listing('comics', { held: true, folders: committed ? [bookFolder] : [] });
    }
    if (path === book) {
      const one = page(`${book}/${name}`);
      return listing(book, {
        held: committed,
        files: [committed ? one : { ...one, state: 'added', reserved: true }],
      });
    }
    return listing(path);
  };
  vi.mocked(getListing).mockImplementation((path: string) => {
    if (path === 'comics' && committed) {
      return new Promise((resolve) => {
        releaseComics = () => resolve(answers(path));
      });
    }
    return Promise.resolve(answers(path));
  });
  vi.mocked(getFolders).mockResolvedValue({ folders: ['comics'] });
  vi.mocked(getWork).mockResolvedValue({ ...IDLE, freeze: freeze('freezing', 0) });
  window.history.replaceState(null, '', toHash({ folder: book, open: null }));
  render(<App />);
  await waitFor(() => expect(tree().getByTitle(name)).toBeTruthy());
  const bookAsked = () => vi.mocked(getListing).mock.calls.filter(([path]) => path === book).length;
  const before = bookAsked();

  committed = true;
  vi.mocked(getFolders).mockResolvedValue({ folders: ['comics', book] });
  vi.mocked(getWork).mockResolvedValue({ ...IDLE, freeze: freeze('done', 1) });
  await waitFor(() => expect(releaseComics).not.toBeNull(), { timeout: 3000 });
  await waitFor(() => expect(bookAsked()).toBeGreaterThan(before));
  await act(async () => {
    releaseComics?.();
    await new Promise((resolve) => setTimeout(resolve, 50));
  });

  await waitFor(() =>
    expect(
      within(tree().getByTitle(name)).getByRole('img', { name: /^On this device$/ }),
    ).toBeTruthy(),
  );
});

describe('the details of the Library', () => {
  /** The facts the pane lists, in order, each as its name and what it says. */
  function facts(pane: ReturnType<typeof within>): [string, string][] {
    return pane
      .getAllByRole('term')
      .map((term) => [term.textContent ?? '', term.nextElementSibling?.textContent ?? '']);
  }

  // With no row focused the pane is the Library's: a box over its items, its
  // name, and the facts a folder has over the whole Library, with where it is
  // kept, what it keeps there, and how much of this device's disk it takes.
  it('describes the Library where no row is focused, every fact in order', async () => {
    vi.mocked(getLibrary).mockResolvedValue({ name: 'books', library_id: 'abc', provider: 'drive' });
    answers = library({ '': ['comics/', 'papers/', 'photos/', 'a.jpg', 'b.pdf'] });
    render(<App />);
    const pane = within(await screen.findByRole('complementary', { name: 'Details' }));
    expect(await pane.findByRole('heading', { name: 'books' })).toBeTruthy();
    expect(await pane.findByText('5 items')).toBeTruthy();
    await waitFor(() => expect(definition(pane, 'On this device')).toBe('3,210 of 12,480 files'));
    expect(facts(pane)).toEqual([
      ['Kind', 'Library'],
      ['Stored on', 'Google Drive'],
      ['Objects on Storage', '214'],
      ['Items', '5'],
      ['Size', size(5_480_000_000)],
      ['Modified', time('2026-10-28T12:14:00Z')],
      ['On this device', '3,210 of 12,480 files'],
      ['Size on this device', size(1_620_000_000)],
    ]);
    // What the held parcels take is in the size on this device, not a fact of
    // its own.
    expect(pane.queryByText('Cached for reading')).toBeNull();
    // It stands nowhere, so no location is drawn over its name.
    expect(pane.queryByText('Library', { selector: 'p' })).toBeNull();

    // A row focused is that row's; let go of, the Library's again.
    const area = screen.getByRole('tree');
    fireEvent.keyDown(area, { key: 'ArrowDown' });
    expect(await pane.findByRole('heading', { name: 'comics' })).toBeTruthy();
    fireEvent.click(area);
    expect(await pane.findByRole('heading', { name: 'books' })).toBeTruthy();
  });

  // A Library nothing has named yet says so in the header's words, dimmed, and
  // one on S3 is said to be stored there.
  it('says a Library with no name yet in the header’s words, and where it is stored', async () => {
    vi.mocked(getLibrary).mockResolvedValue({ name: null, library_id: 'abc', provider: 's3' });
    vi.mocked(getLibraryTotals).mockResolvedValue({
      ...TOTALS,
      files_present: TOTALS.files_total,
      size_on_device: TOTALS.size,
      held_parcels: null,
    });
    answers = library({ '': ['comics/'] });
    render(<App />);
    const pane = within(await screen.findByRole('complementary', { name: 'Details' }));
    const heading = await pane.findByRole('heading', { name: 'a Library with no name yet (ID abc)' });
    expect(heading.style.color).not.toBe('');
    expect(within(screen.getByRole('banner')).getByTestId('library').textContent).toBe(
      'a Library with no name yet (ID abc)',
    );
    await waitFor(() => expect(definition(pane, 'Stored on')).toBe('S3'));
    expect(await pane.findByText('1 item')).toBeTruthy();
    expect(definition(pane, 'Items')).toBe('1');
    await waitFor(() => expect(definition(pane, 'On this device')).toBe('All 12,480 files'));
    // Parcels that could not be counted leave the present files' part, which
    // is drawn rather than nothing.
    expect(definition(pane, 'Size on this device')).toBe(size(TOTALS.size));
  });

  // The facts that will not come are said so, and not drawn as still coming.
  it('says a refused count as refused', async () => {
    vi.mocked(getLibraryTotals).mockRejectedValue(new Refusal('server', 500, 'the catalog could not be read'));
    answers = library({ '': ['comics/'] });
    render(<App />);
    const pane = within(await screen.findByRole('complementary', { name: 'Details' }));
    await waitFor(() => expect(definition(pane, 'On this device')).toBe('—'));
    expect(definition(pane, 'Kind')).toBe('Library');
    await waitFor(() => expect(definition(pane, 'Items')).toBe('1'));
  });

  // What this device holds to read again is the pane's to say, in the size on
  // this device: the Activity row says nothing of it.
  it('leaves the parcels this device holds out of the Activity row', async () => {
    answers = library({ '': ['comics/'] });
    render(<App />);
    const pane = within(await screen.findByRole('complementary', { name: 'Details' }));
    await waitFor(() => expect(definition(pane, 'Size on this device')).toBe(size(1_620_000_000)));
    expect(activitySaid()).not.toMatch(/parcel/);
    expect(activitySaid()).not.toContain(size(1_400_000_000));
    expect(activitySaid()).not.toContain(size(1_620_000_000));
  });

  // The facts follow the Library: a change to it has the root asked again,
  // and the totals with it.
  it('follows a change to the Library', async () => {
    let deleted = false;
    answers = (path) =>
      path === ''
        ? listing('', {
            folders: [
              { name: 'albums', path: 'albums', mapped: true, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null },
              ...(deleted
                ? []
                : [{ name: 'comics', path: 'comics', mapped: true, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null }]),
            ],
          })
        : listing(path, { held: true, files: [page(`${path}/1.jpg`)] });
    vi.mocked(getFolders).mockResolvedValue({ folders: ['albums', 'comics'] });
    render(<App />);
    const pane = within(await screen.findByRole('complementary', { name: 'Details' }));
    await waitFor(() => expect(definition(pane, 'On this device')).toBe('3,210 of 12,480 files'));
    await waitFor(() => expect(definition(pane, 'Items')).toBe('2'));

    await deleteFromTree('comics', 'comics', () => {
      deleted = true;
      vi.mocked(getFolders).mockResolvedValue({ folders: ['albums'] });
      vi.mocked(getLibraryTotals).mockResolvedValue({
        ...TOTALS,
        objects: 213,
        files_total: 12_477,
        files_present: 3_207,
        size_on_device: 1_610_000_000,
      });
    });
    // Delete focused the row it was pressed on; let go of, the pane is the
    // Library's again.
    fireEvent.click(screen.getByRole('tree'));
    await waitFor(() => expect(definition(pane, 'On this device')).toBe('3,207 of 12,477 files'), {
      timeout: 3000,
    });
    expect(definition(pane, 'Objects on Storage')).toBe('213');
    expect(definition(pane, 'Size on this device')).toBe(size(1_610_000_000));
    await waitFor(() => expect(definition(pane, 'Items')).toBe('1'));
  });
});

describe('the end of a deletion', () => {
  // A mapped top-level folder whose last Entry left is an empty mapped prefix
  // now, which only the root's listing names: it is asked again, so the tree
  // goes on drawing the folder, and the screen stays where it is.
  it('asks the root again where the screen is elsewhere, and keeps the folder drawn', async () => {
    let deleted = false;
    answers = (path) =>
      path === ''
        ? deleted
          ? listing('', {
              folders: [{ name: 'albums', path: 'albums', mapped: true, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null }],
              empty_mapped_prefixes: ['comics'],
            })
          : listing('', {
              folders: [
                { name: 'albums', path: 'albums', mapped: true, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null },
                { name: 'comics', path: 'comics', mapped: true, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null },
              ],
            })
        : listing(path, { held: true, files: [page(`${path}/1.jpg`)] });
    vi.mocked(getFolders).mockResolvedValue({ folders: ['albums', 'comics'] });
    window.history.replaceState(null, '', toHash({ folder: 'albums', open: null }));
    render(<App />);
    await waitFor(() => expect(tree().getByTitle('comics')).toBeTruthy());
    await waitFor(() => expect(rootAsked()).toBe(1));

    const on = await deleteFromTree('comics', 'comics', () => {
      deleted = true;
      vi.mocked(getFolders).mockResolvedValue({ folders: ['albums'] });
    });

    await waitFor(() => expect(activitySaid()).toContain('removed from the Library'), {
      timeout: 3000,
    });
    await waitFor(() => expect(rootAsked()).toBe(2));
    await waitFor(() => expect(tree().getByTitle('comics').textContent).toContain('not in Library'));
    expect(shownFolder()).toBe(on);
  });

  // At the root the listing asked again is the root's own, and nothing else is
  // asked for it.
  it('asks the root once where the screen is on it', async () => {
    answers = (path) =>
      path === ''
        ? listing('', {
            folders: [{ name: 'comics', path: 'comics', mapped: true, present_throughout: false, files_total: 1, files_present: 0, size: 0, mtime: null }],
          })
        : listing(path, { held: true });
    vi.mocked(getFolders).mockResolvedValue({ folders: ['comics'] });
    render(<App />);
    await waitFor(() => expect(tree().getByTitle('comics')).toBeTruthy());
    expect(rootAsked()).toBe(1);

    await deleteFromTree('comics', 'comics', () => {
      vi.mocked(getFolders).mockResolvedValue({ folders: [] });
    });
    await waitFor(() => expect(activitySaid()).toContain('removed from the Library'), {
      timeout: 3000,
    });
    // The list's own listing, asked again for the deletion, and nothing more.
    await waitFor(() => expect(rootAsked()).toBe(2));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(rootAsked()).toBe(2);
  });

  // The folder on the screen gone, the list moves to the nearest folder above
  // that the Library still holds, and the panel says what the deletion came to.
  it('moves the list up from a folder the deletion took away', async () => {
    answers = library({
      '': ['comics/'],
      comics: ['Other/', 'Series/', '1.jpg'],
      'comics/Other': ['1.jpg'],
      'comics/Series': ['1.jpg'],
    });
    vi.mocked(getFolders).mockResolvedValue({
      folders: ['comics', 'comics/Other', 'comics/Series'],
    });
    window.history.replaceState(null, '', toHash({ folder: 'comics/Series', open: null }));
    render(<App />);
    await waitFor(() => expect(tree().getAllByTitle('1.jpg').length).toBeGreaterThan(0));

    await deleteFromTree('Series', 'comics/Series', () => {
      vi.mocked(getFolders).mockResolvedValue({ folders: ['comics', 'comics/Other'] });
    });
    await waitFor(() => expect(shownFolder()).toBe('comics'), {
      timeout: 3000,
    });
    expect(activitySaid()).toContain('removed from the Library');
  });

  it('moves the list to the root where nothing above is held any longer', async () => {
    answers = library({
      '': ['albums/', 'comics/'],
      albums: ['1.jpg'],
      comics: ['Series/'],
      'comics/Series': ['1.jpg'],
    });
    vi.mocked(getFolders).mockResolvedValue({ folders: ['albums', 'comics', 'comics/Series'] });
    window.history.replaceState(null, '', toHash({ folder: 'comics/Series', open: null }));
    render(<App />);
    await waitFor(() => expect(tree().getAllByTitle('1.jpg').length).toBeGreaterThan(0));

    await deleteFromTree('Series', 'comics/Series', () => {
      vi.mocked(getFolders).mockResolvedValue({ folders: ['albums'] });
    });
    await waitFor(() => expect(shownFolder()).toBe(''), {
      timeout: 3000,
    });
    expect(activitySaid()).toContain('removed from the Library');
  });

  it('leaves the screen where it is when the folder deleted is elsewhere', async () => {
    answers = library({ '': ['albums/', 'comics/'], albums: ['1.jpg'], comics: ['1.jpg'] });
    vi.mocked(getFolders).mockResolvedValue({ folders: ['albums', 'comics'] });
    window.history.replaceState(null, '', toHash({ folder: 'albums', open: null }));
    render(<App />);
    await waitFor(() => expect(tree().getAllByTitle('1.jpg').length).toBeGreaterThan(0));

    const on = await deleteFromTree('comics', 'comics', () => {
      vi.mocked(getFolders).mockResolvedValue({ folders: ['albums'] });
      answers = library({ '': ['albums/'], albums: ['1.jpg'] });
    });
    await waitFor(() => expect(activitySaid()).toContain('removed from the Library'), {
      timeout: 3000,
    });
    await waitFor(() => expect(tree().queryByTitle('comics')).toBeNull());
    expect(shownFolder()).toBe(on);
  });
});

// The tree draws from the listings alone, so a refusal of the Library's
// folders would otherwise leave nothing on the screen saying it, and nothing
// to press to ask again — while the stranded folders and the way out of a
// deleted folder wait on that answer.
it('says a refusal of the Library’s folders over the tree, and asks again', async () => {
  answers = library({ '': ['comics/'] });
  vi.mocked(getFolders).mockRejectedValue(new Refusal('server', 500, 'the catalog could not be read'));
  render(<App />);
  await tree().findByTitle('comics');
  expect(await tree().findByText('the catalog could not be read')).toBeTruthy();

  vi.mocked(getFolders).mockResolvedValue({ folders: ['comics'] });
  fireEvent.click(tree().getByRole('button', { name: 'try again' }));
  await waitFor(() => expect(tree().queryByText('the catalog could not be read')).toBeNull());
  expect(tree().getByTitle('comics')).toBeTruthy();
});

/** A request that got no answer at all, as the gateway mints one. */
function dropped(): Refusal {
  return new Refusal('unreachable', 0, 'the coffret server did not answer');
}

// A network that moves under a load — Wi-Fi or a VPN switching, or the host's
// interfaces changing — aborts the requests in flight with no answer. Asked
// again a moment later, the same listing is answered, so the tree is drawn
// without anybody pressing "try again".
it('asks again on its own for a listing the network dropped, and draws the tree', async () => {
  answers = library({ '': ['comics/'] });
  vi.mocked(getListing).mockRejectedValueOnce(dropped());
  render(<App />);

  expect(await tree().findByTitle('comics')).toBeTruthy();
  expect(rootAsked()).toBe(2);
  expect(screen.queryByText('the coffret server did not answer')).toBeNull();
  expect(screen.queryByRole('button', { name: 'try again' })).toBeNull();
});

// An answer that refuses is the server's own word, and the same request would
// meet it again: it is drawn at once, with "try again", and not asked again
// until that is pressed.
it('draws a listing the server refused at once, and does not ask again on its own', async () => {
  answers = library({ '': ['comics/'] });
  vi.mocked(getListing).mockRejectedValue(new Refusal('server', 500, 'the catalog could not be read'));
  render(<App />);

  expect(await tree().findByText('the catalog could not be read')).toBeTruthy();
  expect(tree().getByRole('button', { name: 'try again' })).toBeTruthy();
  await act(() => new Promise((resolve) => setTimeout(resolve, DROPPED_PAUSES_MS[0] * 3)));
  expect(rootAsked()).toBe(1);
});

// A server that never answers is still said to be one, once the attempts are
// spent — and nothing more is asked until "try again" is pressed.
it('says the server did not answer once every attempt the network dropped is spent', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    answers = library({ '': ['comics/'] });
    vi.mocked(getListing).mockRejectedValue(dropped());
    render(<App />);
    const spent = DROPPED_PAUSES_MS.reduce((all, one) => all + one, 0);

    await act(() => vi.advanceTimersByTimeAsync(spent + 100));
    expect(tree().getByText('the coffret server did not answer')).toBeTruthy();
    expect(tree().getByRole('button', { name: 'try again' })).toBeTruthy();
    expect(rootAsked()).toBe(DROPPED_PAUSES_MS.length + 1);

    await act(() => vi.advanceTimersByTimeAsync(spent));
    expect(rootAsked()).toBe(DROPPED_PAUSES_MS.length + 1);
  } finally {
    vi.useRealTimers();
  }
});

// LA-36: the one stop the server refuses for what it is, of an add whose
// replaced file cannot be put back, already says what could not be stopped;
// the panel says that sentence as it is, once, and offers the Stop again.
it('says a refused stop in the server’s own words, and offers the Stop again', async () => {
  answers = library({ '': ['books/'] });
  vi.mocked(getWork).mockResolvedValue({
    ...IDLE,
    freeze: {
      run: 2,
      folder: 'books/vol-1',
      packs: 0,
      entries: 0,
      findings: [],
      step: null,
      waits: false,
      waiting: [],
      stopping: [],
      discarded: [],
      displaced: [],
      stop: 'offered',
      status: 'freezing',
      stopped: null,
    },
  });
  const refusal =
    'could not stop adding to books/vol-1 — books/vol-1/cover.png replaced a file that cannot be put back';
  vi.mocked(stopWork).mockRejectedValue(new Refusal('conflict', 409, refusal));
  render(<App />);
  await tree().findByTitle('books');
  fireEvent.click(screen.getByRole('button', { name: 'Activity' }));
  const stop = await screen.findByRole('button', { name: /^Stop — packing books\/vol-1/ });
  await act(async () => {
    fireEvent.click(stop);
  });
  expect(stopWork).toHaveBeenCalledWith({ freeze: 2 });
  await waitFor(() => expect(activitySaid()).toContain(refusal));
  expect(activitySaid()).not.toContain('could not stop it');
  expect(screen.getByRole('button', { name: /^Stop — packing books\/vol-1/ })).toBeTruthy();
});

describe('the locked Library', () => {
  /** A Library locked on the server: every question refused as locked, the work answer saying so. */
  function lockedServer() {
    const refusal = () => Promise.reject(new Refusal('locked', 423, 'the Library is locked'));
    vi.mocked(getWork).mockResolvedValue({ ...IDLE, library: 'locked' });
    vi.mocked(getLibrary).mockImplementation(refusal);
    vi.mocked(getLibraryTotals).mockImplementation(refusal);
    vi.mocked(getFolders).mockImplementation(refusal);
    vi.mocked(getListing).mockImplementation(refusal);
    // A press of Unlock is answered: the app's window is open, and the
    // Passphrase is not typed yet.
    vi.mocked(askToUnlock).mockResolvedValue({
      library: 'locked',
      message: "enter the Passphrase in the Coffret app's Passphrase window",
    });
  }

  /** The Passphrase typed in the app's own window: the server answers again. */
  function unlockedServer() {
    vi.mocked(getWork).mockResolvedValue(IDLE);
    vi.mocked(getLibrary).mockResolvedValue({ name: 'main', library_id: '1', provider: 's3' });
    vi.mocked(getLibraryTotals).mockResolvedValue(TOTALS);
    vi.mocked(getFolders).mockResolvedValue({ folders: [] });
    vi.mocked(getListing).mockImplementation((path: string) => Promise.resolve(answers(path)));
    vi.mocked(askToUnlock).mockResolvedValue({ library: 'unlocked', message: 'the Library is open' });
  }

  /** The Activity row along the bottom. */
  function activity() {
    return within(screen.getByRole('contentinfo', { name: 'Activity' }));
  }

  // DK-4: a server that locked itself after the idle interval says so in the
  // work answer, and the locked screen says it in one line, with the interval.
  it('says why the Library locked where the work answer gives the idle interval', async () => {
    answers = library({ '': ['comics/'] });
    lockedServer();
    vi.mocked(getWork).mockResolvedValue({
      ...IDLE,
      library: 'locked',
      lock: { cause: 'idle', idle_seconds: 30 * 60 },
    });
    render(<App />);

    expect(await tree().findByText('Locked after 30 minutes without use.')).toBeTruthy();
    expect(tree().getByRole('heading', { name: LOCKED_HEADING })).toBeTruthy();
    expect(tree().getByRole('button', { name: UNLOCK })).toBeTruthy();
  });

  // One locked state, in the main area and the Activity row, and nothing in
  // a refusal's words: no "try again", no tab or window, no bar under the screen.
  it('draws one locked state in place of the tree, with Unlock in the main area and the Activity row', async () => {
    answers = library({ '': ['comics/'] });
    lockedServer();
    render(<App />);

    expect(await tree().findByRole('heading', { name: LOCKED_HEADING })).toBeTruthy();
    // The answer gave no reason for the lock, so none is drawn (spec: DK-4).
    expect(tree().queryByText(/^Locked after/)).toBeNull();
    expect(tree().getByRole('button', { name: UNLOCK })).toBeTruthy();
    expect(tree().queryByTitle('comics')).toBeNull();
    expect(screen.queryByRole('tree')).toBeNull();
    expect(screen.queryByRole('button', { name: 'try again' })).toBeNull();

    expect(activity().getByText(LOCKED)).toBeTruthy();
    expect(activity().getByRole('button', { name: UNLOCK })).toBeTruthy();
    expect((activity().getByRole('button', { name: CHECKING }) as HTMLButtonElement).disabled).toBe(true);
    const add = within(screen.getByRole('banner')).getByRole('button', { name: 'Add files' }) as HTMLButtonElement;
    expect(add.disabled).toBe(true);

    expect(screen.queryAllByText(/the Library is locked/)).toEqual([]);
    expect(document.body.textContent).not.toMatch(/\btab\b/i);
  });

  // DK-1: the lock lands under a page somebody is looking at. The screen turns
  // to its locked state and asks nothing: the Passphrase window comes forward
  // only when Unlock is pressed, and the press is the one ask.
  it('asks for no unlock when the lock lands in front of somebody, until Unlock is pressed', async () => {
    answers = library({ '': ['comics/'] });
    const focused = vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    onTestFinished(() => focused.mockRestore());
    render(<App />);
    await tree().findByTitle('comics');

    // Away while the lock lands, then back: coming back in front asks what
    // the server is doing, and hears the lock.
    focused.mockReturnValue(false);
    act(() => {
      window.dispatchEvent(new Event('blur'));
    });
    lockedServer();
    focused.mockReturnValue(true);
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    const main = await tree().findByRole('button', { name: UNLOCK });
    expect(screen.getByRole('heading', { name: LOCKED_HEADING })).toBeTruthy();
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(askToUnlock).not.toHaveBeenCalled();

    fireEvent.click(main);
    await waitFor(() => expect(askToUnlock).toHaveBeenCalledTimes(1));
    expect(await tree().findByText("enter the Passphrase in the Coffret app's Passphrase window")).toBeTruthy();
  });

  // Either Unlock asks the server for the unlock; once the server holds the
  // Library again the screen asks its questions again by itself, and the tree
  // is back without a reload.
  for (const where of ['main area', 'Activity row'] as const) {
    it(`comes back to the tree once unlocked from the ${where}'s Unlock`, async () => {
      answers = library({ '': ['comics/'] });
      lockedServer();
      render(<App />);
      const main = await tree().findByRole('button', { name: UNLOCK });
      await waitFor(() => expect(main.hasAttribute('disabled')).toBe(false));
      const asked = vi.mocked(askToUnlock).mock.calls.length;

      unlockedServer();
      fireEvent.click(where === 'main area' ? main : activity().getByRole('button', { name: UNLOCK }));
      await waitFor(() => expect(askToUnlock).toHaveBeenCalledTimes(asked + 1));

      expect(await tree().findByTitle('comics')).toBeTruthy();
      expect(screen.queryByRole('heading', { name: LOCKED_HEADING })).toBeNull();
      expect(screen.queryByText(LOCKED)).toBeNull();
      expect((activity().getByRole('button', { name: CHECKING }) as HTMLButtonElement).disabled).toBe(false);
      const add = within(screen.getByRole('banner')).getByRole('button', { name: 'Add files' }) as HTMLButtonElement;
      expect(add.disabled).toBe(false);
      expect(within(screen.getByRole('banner')).getByTestId('library').textContent).toBe('main');
    });
  }
});

// Opening a row is a toggle, the same from a double-click and from `Enter`.
describe('opening a row again', () => {
  /** The reader's sheet, where it is open. */
  function reader() {
    return screen.queryByRole('region', { name: 'Reader' });
  }

  for (const how of ['double-click', 'Enter'] as const) {
    /** Opens the row named, by `how`: a double-click on it, or `Enter` with the focus on it. */
    const open = (name: string) => {
      const row = tree().getByTitle(name);
      fireEvent.click(row);
      if (how === 'double-click') {
        fireEvent.doubleClick(row);
      } else {
        fireEvent.keyDown(screen.getByRole('tree'), { key: 'Enter' });
      }
    };

    it(`opens a closed folder and the reader on it, with images or without, by ${how}`, async () => {
      answers = library({ '': ['comics/', 'empty/'], comics: ['001.jpg'], empty: ['notes/'], 'empty/notes': [] });
      render(<App />);
      await tree().findByTitle('comics');

      open('comics');
      expect(await within((await screen.findByRole('region', { name: 'Reader' }))).findByAltText('cover of comics')).toBeTruthy();
      expect(tree().getByLabelText('collapse comics')).toBeTruthy();
      expect(parseHash(window.location.hash).cover).toBe('comics');

      open('empty');
      await waitFor(() => expect(parseHash(window.location.hash).cover).toBe('empty'));
      expect(await within(reader() as HTMLElement).findByText(NO_IMAGES)).toBeTruthy();
      expect(tree().getByLabelText('collapse empty')).toBeTruthy();
      expect(screen.queryByText(/holds nothing the reader can show/)).toBeNull();
    });

    it(`closes an open folder, and the reader showing it or anything in it, by ${how}`, async () => {
      answers = library({ '': ['comics/'], comics: ['Series/'], 'comics/Series': ['001.jpg', '002.jpg'] });
      render(<App />);
      await tree().findByTitle('comics');

      // The reader on the folder itself.
      open('comics');
      await waitFor(() => expect(parseHash(window.location.hash).cover).toBe('comics'));
      await tree().findByTitle('Series');
      open('comics');
      await waitFor(() => expect(reader()).toBeNull());
      expect(tree().getByLabelText('expand comics')).toBeTruthy();
      expect(tree().queryByTitle('Series')).toBeNull();
      expect(parseHash(window.location.hash)).toEqual({ folder: '', open: null });

      // The reader on a file inside it, two levels down: opened on the
      // folder, and following the focus onto the file.
      open('comics');
      await tree().findByTitle('Series');
      open('Series');
      fireEvent.click(await tree().findByTitle('001.jpg'));
      await waitFor(() => expect(parseHash(window.location.hash).open).toBe('comics/Series/001.jpg'));
      expect(reader()).toBeTruthy();
      // By `Enter` the reader has followed the click's focus onto the folder
      // by then, and a folder is under itself: it closes all the same.
      open('comics');
      await waitFor(() => expect(reader()).toBeNull());
      expect(tree().queryByTitle('Series')).toBeNull();
    });

    it(`closes the reader on the file it shows, and opens any other, by ${how}`, async () => {
      answers = library({ '': ['comics/'], comics: ['001.jpg', '002.jpg'] });
      render(<App />);
      await tree().findByTitle('comics');
      open('comics');
      await tree().findByTitle('001.jpg');

      // The reader on one file, following the focus onto it.
      fireEvent.click(tree().getByTitle('001.jpg'));
      await waitFor(() => expect(parseHash(window.location.hash).open).toBe('comics/001.jpg'));
      if (how === 'Enter') {
        // `Enter` opens the focused row, which the open sheet already shows:
        // another file is opened by it from a shut sheet.
        fireEvent.keyDown(screen.getByRole('tree'), { key: 'Escape' });
        await waitFor(() => expect(reader()).toBeNull());
      }
      open('002.jpg');
      await waitFor(() => expect(parseHash(window.location.hash).open).toBe('comics/002.jpg'));
      expect(reader()).toBeTruthy();

      open('002.jpg');
      await waitFor(() => expect(reader()).toBeNull());
      expect(parseHash(window.location.hash)).toEqual({ folder: 'comics', open: null });
      // The folder stays open, and the focus where the reading stopped.
      expect(tree().getByTitle('002.jpg').getAttribute('aria-selected')).toBe('true');
    });
  }

  // A folder this device has not mapped is not opened in the reader, and
  // says why, as before.
  it('says why a folder this device has not mapped does not open', async () => {
    const base = library({ '': ['away/'], away: ['001.jpg'] });
    answers = (path) => (path === 'away' ? { ...base(path), mapped: false } : base(path));
    render(<App />);
    await tree().findByTitle('away');
    fireEvent.click(tree().getByTitle('away'));
    fireEvent.doubleClick(tree().getByTitle('away'));
    expect(await screen.findByText(unmappedLine('open', true))).toBeTruthy();
    expect(reader()).toBeNull();
  });
});

// A rename is background work (spec: LA-31): the dialog closes as soon as the
// server has accepted it, the folder is drawn at its new name as being moved
// until the move ends, and then it is the Library's there — or, refused once
// its turn came, back at its old name with the reason in the Activity panel.
describe('a rename carried on in the background', () => {
  const pair: MovePair = { from: 'comics/vol-1', to: 'comics/Vol. 1' };
  const PENDING: Work = { ...IDLE, turn: 'freeze', moves: [{ run: 1, pairs: [pair], waits: true }] };

  function ended(status: 'done' | 'stopped'): Work {
    const run =
      status === 'done'
        ? { status, stopped: null }
        : {
            status,
            stopped: {
              kind: 'refused_move' as const,
              reason: 'edited' as const,
              surfaced: null,
              message: 'a file of it changed on this device since it was placed',
            },
          };
    const logged: Logged = {
      id: 1,
      at: '2026-11-10T10:00:00Z',
      settled: false,
      kind: 'move',
      run: { run: 1, pairs: [pair], entries: 2, relocated: 2, left: 0, unrelocated: null, findings: [], ...run },
    };
    return { ...IDLE, log: [logged] };
  }

  async function renamed() {
    answers = library({ '': ['comics/'], comics: ['vol-1/', 'vol-2/'] });
    vi.mocked(previewMove).mockResolvedValue({
      pairs: [pair],
      entries: 2,
      following: 2,
      leaving: 0,
      leaving_bytes: 0,
      edited: [],
      uploading: [],
      refused: [],
    });
    // Pending from the moment the server accepts it, behind a book being packed.
    vi.mocked(moveEntries).mockImplementation(() => {
      vi.mocked(getWork).mockResolvedValue(PENDING);
      return Promise.resolve({ run: 1, work: PENDING });
    });
    window.history.replaceState(null, '', '#path=comics');
    render(<App />);
    fireEvent.click(await tree().findByLabelText('actions for vol-1'));
    fireEvent.click(tree().getByRole('menuitem', { name: 'Rename…' }));
    const dialog = await screen.findByRole('dialog', { name: 'Rename “vol-1”' });
    fireEvent.change(within(dialog).getByLabelText('new name'), { target: { value: 'Vol. 1' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Rename' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  }

  function rowOf(path: string): HTMLElement | null {
    return document.querySelector(`tr[data-key="folder:${path}"]`);
  }

  it('draws the folder at its new name as being moved, and then as the Library’s', async () => {
    await renamed();
    expect(moveEntries).toHaveBeenCalledWith([pair]);
    await waitFor(() => expect(rowOf('comics/Vol. 1')).not.toBeNull());
    expect(rowOf('comics/Vol. 1')?.getAttribute('aria-busy')).toBe('true');
    expect(rowOf('comics/Vol. 1')?.textContent).toContain('being moved…');
    expect(rowOf('comics/vol-1')).toBeNull();
    expect(screen.getAllByText(/moving comics\/vol-1 → comics\/Vol\. 1 — waiting for the packing/).length).toBeGreaterThan(0);

    answers = library({ '': ['comics/'], comics: ['Vol. 1/', 'vol-2/'] });
    vi.mocked(getWork).mockResolvedValue(ended('done'));
    await waitFor(() => expect(rowOf('comics/Vol. 1')?.getAttribute('aria-busy')).toBeNull(), { timeout: 3000 });
    expect(rowOf('comics/Vol. 1')?.textContent).not.toContain('being moved…');
    expect(rowOf('comics/vol-1')).toBeNull();
  });

  it('puts the folder back at its old name, and says why, where the move was refused under its turn', async () => {
    await renamed();
    await waitFor(() => expect(rowOf('comics/Vol. 1')).not.toBeNull());

    vi.mocked(getWork).mockResolvedValue(ended('stopped'));
    await waitFor(() => expect(rowOf('comics/vol-1')).not.toBeNull(), { timeout: 3000 });
    expect(rowOf('comics/Vol. 1')).toBeNull();
    expect(
      screen.getAllByText(
        'could not move comics/vol-1 → comics/Vol. 1 — a file of it changed on this device since it was placed',
      ).length,
    ).toBeGreaterThan(0);
  });
});
