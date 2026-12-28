// The desktop app on a device that holds no Library: the Passphrase window
// offers the form that joins one kept in Google Drive, which can be submitted
// with no folder, and a Recovery Code that is not one is refused there.
//
// It stops short of the consent, which is a person's to give: the refusal is
// made before a consent page is asked for, so nothing is opened in a browser
// and nothing reaches Google. What a join does from there is walked over a
// stand-in for Drive by the core's own tests.

import path from 'node:path';

import { _electron, expect, test } from '@playwright/test';

import { fromEnvironment } from './environment';

const setting = fromEnvironment();

/** It names no client: the join is refused before it is used. */
const CLIENT_ID = 'coffret-e2e.apps.googleusercontent.com';

const NOT_A_CODE = 'coffret1notarecoverycode';

test('offer to join a Library where the device holds none, and refuse a malformed Recovery Code', async () => {
  const inherited = Object.entries(process.env).filter(
    (entry): entry is [string, string] => entry[1] !== undefined,
  );
  const app = await _electron.launch({
    executablePath: setting.electronBinary,
    args: [setting.appDir, `--user-data-dir=${setting.joiningUserDataDir}`, ...setting.electronSwitches],
    env: {
      ...Object.fromEntries(inherited),
      COFFRET_STATE_DIR: setting.joiningStateDir,
      // Apart from the other journey's, which reads its own log.
      COFFRET_LOG_DIR: path.join(setting.logDir, 'joining'),
    },
  });
  try {
    const door = await app.firstWindow();
    const join = door.locator('#join');
    await expect(join).toBeVisible();
    await expect(door.locator('#unlock')).toBeHidden();
    for (const secret of ['Recovery Code', 'OAuth client secret', 'Passphrase']) {
      for (const field of await door.getByLabel(secret).all()) {
        await expect(field).toHaveAttribute('type', 'password');
      }
    }

    // The Library is found by its Recovery Code. Its folder is folded away, for
    // whoever wants to give it, and the form goes without.
    const folder = door.locator('#folder');
    await expect(folder).toBeHidden();
    await expect(folder).not.toHaveAttribute('required');
    await door.locator('#locating summary').click();
    await expect(folder).toBeVisible();
    await door.locator('#locating summary').click();
    await expect(folder).toBeHidden();

    await door.locator('#client-id').fill(CLIENT_ID);
    await door.locator('#recovery-code').fill(NOT_A_CODE);
    await door.locator('#chosen').fill(setting.passphrase);
    await door.locator('#chosen-again').fill(setting.passphrase);
    await door.screenshot({ path: path.join(setting.screenshots, 'desktop', '07-join.png') });
    await door.locator('#begin').click();

    // Said in the form, which was submitted without a folder and can be
    // submitted again: what is not a secret is still there, and every secret is
    // gone.
    const refusal = door.locator('#join-refusal');
    await expect(refusal).toContainText('not a Recovery Code');
    await expect(refusal).not.toContainText(NOT_A_CODE);
    await expect(join).toBeVisible();
    await expect(door.locator('#begin')).toBeEnabled();
    await expect(door.locator('#client-id')).toHaveValue(CLIENT_ID);
    for (const secret of ['#recovery-code', '#chosen', '#chosen-again']) {
      await expect(door.locator(secret)).toHaveValue('');
    }
    await door.screenshot({ path: path.join(setting.screenshots, 'desktop', '08-join-refused.png') });
  } finally {
    await app.close().catch(() => {});
  }
});
