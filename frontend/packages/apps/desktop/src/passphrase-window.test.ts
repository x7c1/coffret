// @vitest-environment jsdom
//
// The Passphrase window's page: the door in `coffret-desktop-core` serves it
// (`src/door/page/`), and the app's shell shows it. These cases run its script
// as it is served, over its own HTML, with the door it asks stood in for by a
// stubbed `fetch`, and follow a join that ends without the Library open back to
// the form `reload` asks the door for.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, expect, it, vi } from 'vitest';

// A path rather than a `URL`: under jsdom the global `URL` is the page's, which
// `readFileSync` does not take.
const PAGE = join(
  dirname(fileURLToPath(import.meta.url)),
  '../../../../../backend/crates/apps/coffret-desktop-core/src/door/page',
);
const HTML = readFileSync(join(PAGE, 'index.html'), 'utf8');
const SCRIPT = readFileSync(join(PAGE, 'unlock.js'), 'utf8');

// How often the page asks where a join stands, as the script says.
const ASK_AGAIN_MS = 500;

const SENTENCE = 'The Library was joined, and could not be opened. Its catalog is damaged.';

// One answer of the door: a body under a status, or no answer at all.
type Answer = { status: number; body: unknown } | 'unanswered';

const answered = (body: unknown, status = 200): Answer => ({ status, body });

// A door answering each path with the next of its answers, in order.
function door(answers: Record<string, Answer[]>): void {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (path: string) => {
      const next = answers[path]?.shift();
      if (next === undefined) {
        throw new Error(`the case gave no answer for ${path}`);
      }
      if (next === 'unanswered') {
        throw new TypeError('Failed to fetch');
      }
      return { ok: next.status < 400, status: next.status, json: async () => next.body };
    }),
  );
}

// Lets every promise the page is waiting on settle.
async function settle(): Promise<void> {
  for (let turn = 0; turn < 50; turn += 1) {
    await Promise.resolve();
  }
}

// Opens the window afresh, with a token, as the shell does, and lets the page
// ask the door what it is for.
async function openWindow(): Promise<void> {
  document.documentElement.innerHTML = new DOMParser()
    .parseFromString(HTML, 'text/html')
    .documentElement.innerHTML.replace(/<script[^>]*><\/script>/, '');
  history.replaceState(null, '', '/#door=window-token');
  new Function(SCRIPT)();
  await settle();
}

// The window waits on a join's consent, then asks where the join stands and
// is told it has ended unopened, and so reloads.
async function aJoinEndsUnopened(): Promise<void> {
  await openWindow();
  expect(byId('under-way').hidden).toBe(false);
  await vi.advanceTimersByTimeAsync(ASK_AGAIN_MS);
  await settle();
}

const byId = (id: string): HTMLElement => {
  const found = document.getElementById(id);
  if (found === null) {
    throw new Error(`the page has no #${id}`);
  }
  return found;
};

const textOf = (id: string): string => byId(id).textContent ?? '';

// What `GET /window` answers while a join waits for its consent.
const WAITING = answered({ mode: 'join', join: { stage: 'waiting' } });

// What `GET /join` answers once the join ended without the Library open.
const UNOPENED = answered({ stage: 'unopened', message: 'Its catalog is damaged.' });

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
});

afterEach(() => {
  vi.clearAllTimers();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it('says the sentence under the join form where the door asks for a join again', async () => {
  door({
    '/window': [WAITING, answered({ mode: 'join', join: { stage: 'refused', message: 'refused' } })],
    '/join': [UNOPENED],
  });
  await aJoinEndsUnopened();

  expect(byId('join').hidden).toBe(false);
  expect(byId('unlock').hidden).toBe(true);
  expect(textOf('join-refusal')).toBe(SENTENCE);
});

it('says the sentence under the ordinary form, which lists the Library, once one is on the device', async () => {
  door({
    '/window': [WAITING, answered({ mode: 'open', libraries: [{ id: 'ab12', name: 'Photos', needs_attention: false }] })],
    '/join': [UNOPENED],
  });
  await aJoinEndsUnopened();

  expect(byId('unlock').hidden).toBe(false);
  expect(byId('join').hidden).toBe(true);
  expect(byId('under-way').hidden).toBe(true);
  const options = [...(byId('library') as HTMLSelectElement).options].map((option) => [option.value, option.text]);
  expect(options).toEqual([['ab12', 'Photos']]);
  expect((byId('open') as HTMLButtonElement).disabled).toBe(false);
  expect(textOf('refusal')).toBe(SENTENCE);
  expect(textOf('join-refusal')).toBe('');
});

it('drops the sentence where the ordinary form can open nothing', async () => {
  door({
    '/window': [WAITING, answered({ mode: 'open', libraries: [] })],
    '/join': [UNOPENED],
  });
  await aJoinEndsUnopened();

  expect(byId('unlock').hidden).toBe(false);
  expect((byId('open') as HTMLButtonElement).disabled).toBe(true);
  expect(textOf('refusal')).toBe('The Library on this device could not be read.');
  expect(textOf('join-refusal')).toBe('');
});

it('says the window has ended, not the sentence, where the door does not answer the reload', async () => {
  door({ '/window': [WAITING, 'unanswered'], '/join': [UNOPENED] });
  await aJoinEndsUnopened();

  expect(byId('unlock').hidden).toBe(false);
  expect((byId('open') as HTMLButtonElement).disabled).toBe(true);
  expect(textOf('refusal')).toBe('The app did not answer.');
  expect(document.body.textContent).not.toContain(SENTENCE);
});

it("says the window has ended, not the sentence, where the door refuses the window's token on the reload", async () => {
  door({
    '/window': [WAITING, answered({ message: 'This window has ended.', ended: true }, 401)],
    '/join': [UNOPENED],
  });
  await aJoinEndsUnopened();

  expect(byId('unlock').hidden).toBe(false);
  expect((byId('open') as HTMLButtonElement).disabled).toBe(true);
  expect(textOf('refusal')).toBe('This window can no longer take the Passphrase. Open it again from the app.');
  expect(document.body.textContent).not.toContain(SENTENCE);
});

it('follows a join the door reports under way again, and drops the sentence', async () => {
  door({
    '/window': [WAITING, answered({ mode: 'join', join: { stage: 'joining' } })],
    '/join': [UNOPENED],
  });
  await aJoinEndsUnopened();

  expect(byId('under-way').hidden).toBe(false);
  expect(byId('join').hidden).toBe(true);
  expect(byId('unlock').hidden).toBe(true);
  expect(textOf('standing')).toBe('Joining the Library…');
  expect(document.body.textContent).not.toContain(SENTENCE);
});
