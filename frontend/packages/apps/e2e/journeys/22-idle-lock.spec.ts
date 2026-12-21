// Coming back to a Library that locked itself, and being told why.
//
// A server locks the Library once nobody has wanted it for the idle interval
// (spec: DK-4), on its own clock and telling nobody. The explorer left open
// over it hears the lock the next time it asks for something, draws its locked
// state, and says in one line why the Library locked: after the interval the
// server runs with — set here to one minute, the shortest there is, so the
// line is the singular one. The interval is a setting, so the line is worded
// from what the server said and not from a constant of the page.
//
// It waits out that minute in real time, as the desktop app's own journey
// does: the interval is set in whole minutes, and the lock runs on the
// server's clock, which the browser cannot move.
//
// A server started from the command line takes the Passphrase only as it
// starts, so the way back is starting it again, which the journey does last,
// with the interval it had before.

import { expect, openExplorer, setting, shot, test, tree } from './journey';

/** The idle interval this journey's server runs with, in minutes. */
const IDLE_MINUTES = 1;

/** What the locked screen says of a lock after that interval. */
const LOCKED_AFTER = 'Locked after 1 minute without use.';

test('come back to a Library that locked itself, and read why', async ({ page, coffret }) => {
  // The full minute of quiet, then the lock, then the way back — more than the
  // three minutes a journey is given by default.
  test.setTimeout(300_000);

  await coffret.stop();
  await coffret.start({ idleMinutes: IDLE_MINUTES });
  await openExplorer(page, { afterRestart: true });
  await page.goto(`/#path=${setting.album}`);
  await expect(tree(page)).toBeVisible();

  // Nobody here: the open page goes on asking what the server is doing, which
  // is not somebody wanting the Library, so the interval runs out under it.
  // A little over the minute, so that the lock has landed.
  await page.waitForTimeout(IDLE_MINUTES * 60_000 + 10_000);

  // Somebody comes back and reloads the page: the first thing it asks is what
  // the server is doing, which says the Library is locked and why, and the
  // page draws its locked state with that reason. (Moving around in the open
  // page asks nothing it has already listed, and a headless browser gives no
  // window focus to make it ask, so the reload is what brings the lock up.)
  await page.reload();
  const locked = page.getByRole('region', { name: 'The Library is locked' });
  await expect(locked).toBeVisible();
  await expect(locked.getByText(LOCKED_AFTER, { exact: true })).toBeVisible();
  await expect(locked.getByRole('button', { name: 'Unlock' })).toBeVisible();
  await shot(page, '01-locked-after-the-idle-interval');

  // Started again with the Passphrase, the server holds the Library open,
  // with the interval the other journeys run under.
  await coffret.stop();
  await coffret.start();
  await openExplorer(page, { afterRestart: true });
  await page.goto(`/#path=${setting.album}`);
  await expect(tree(page)).toBeVisible();
  await expect(page.getByText(LOCKED_AFTER)).toHaveCount(0);
});
