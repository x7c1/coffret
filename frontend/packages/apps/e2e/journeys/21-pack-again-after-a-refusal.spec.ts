// A book a file and a folder at one path refused, packed again from the
// Activity panel once the file is renamed.
//
// A freeze is refused whole where a file it selects would make a path both a
// file and a folder (spec: EP-6, PK-17): nothing is packed, the drop's pages
// stay on the disk waiting for their Pack, and the line in the Activity panel
// says to rename the file, then pack again. The second half of that sentence
// is a button on the line, as it is on the line of a freeze Storage stopped,
// so that a person who has renamed the file does not have to find the folder
// and open its Pack dialog again.
//
// What it packs again is what the drop asked for (spec: PK-17), with the
// renamed file beside it: the pages the drop carried, and the files of the
// folder no Entry stands at yet — the renamed one stands at a path the drop
// never wrote — and not a photograph added to the folder meanwhile as a
// one-file Entry of its own, which nobody asked to have packed.
//
// The clash is one this device cannot see coming. The other device commits a
// page under a folder named like a file of the book, and this device has not
// caught up when the book is dropped: the question names the book's folder as
// new, and only the freeze, which catches up before it scans (spec: CK-9),
// finds the folder in the Library where the book has a file.

import { copyFile, mkdir, mkdtemp, readdir, rename, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { addAsAPack, bookCalled, dropFolderOnto } from './books';
import {
  dropFileOnto,
  expect,
  openActivity,
  photo,
  row,
  rowsNamed,
  setting,
  shot,
  stateIcon,
  test,
  ON_THIS_DEVICE,
  TO_BE_PACKED,
} from './journey';
import { commitElsewhere } from './uploader';

/** What the refused book is called. */
const REFUSED = 'refused-in-the-browser';

/** The file of the book whose name the other device commits a folder under. */
const CLASH = 'notes';

/** What the file is renamed to, which no folder of the Library is called. */
const RENAMED = 'notes.txt';

/** The photograph added to the book's folder as an Entry of its own. */
const BESIDE = 'beside-the-book.jpg';

/** How long the book has to reach MinIO and be committed. */
const FREEZE_MS = 120_000;

/** `entry`, an Entry Path under the mapped prefix, as a path under `root`. */
function under(root: string, entry: string): string {
  return path.join(root, entry.slice(entry.indexOf('/') + 1));
}

test('pack a book a file and a folder refused, rename the file, and pack again', async ({
  page,
}) => {
  const pages = (await readdir(setting.importDir)).sort();
  const book = await bookCalled(REFUSED);
  await writeFile(path.join(book, CLASH), 'what the reader noted down\n');

  // The other device makes `notes` a folder of the Library, under the folder
  // the book is about to land in.
  const folder = `${setting.album}/${REFUSED}/${CLASH}`;
  await mkdir(under(setting.uploaderRoot, folder), { recursive: true });
  await commitElsewhere(setting, `${folder}/${photo(0)}`, setting.refreshFile);

  // This device has not caught up, so the drop is asked about as any other.
  await page.goto(`/#path=${setting.album}`);
  await dropFolderOnto(row(page, photo(0)), book);
  await addAsAPack(page, REFUSED, setting.importPages + 1);

  // The freeze caught up first, found `notes` both a file of the book and a
  // folder of the Library, and packed nothing: the line says to rename the
  // file, then pack again, and offers it.
  await openActivity(page);
  const line = page.getByRole('listitem').filter({ hasText: /then pack again/ });
  await expect(line).toBeVisible({ timeout: FREEZE_MS });
  await expect(line.getByRole('button', { name: 'pack again' })).toBeVisible();
  await page.goto(`/#path=${setting.album}/${REFUSED}`);
  await expect(stateIcon(page, pages[0])).toHaveAccessibleName(TO_BE_PACKED);
  await shot(page, '01-refused-for-a-file-and-a-folder');

  // A photograph dropped into the folder meanwhile, on its own, goes up as an
  // Entry of its own; the book's line still offers to pack the book again.
  const loose = path.join(await mkdtemp(path.join(tmpdir(), 'coffret-beside-')), BESIDE);
  await copyFile(setting.dropFile, loose);
  await dropFileOnto(page, row(page, pages[0]), loose);
  const question = page.getByRole('dialog', { name: /^Add to / });
  await expect(question).toContainText('1 file');
  await question.getByRole('button', { name: 'Add', exact: true }).click();
  await expect(stateIcon(page, BESIDE)).toHaveAccessibleName(ON_THIS_DEVICE, { timeout: FREEZE_MS });

  // Renamed on the disk, as a person would in their file manager.
  const clashing = under(setting.deviceRoot, `${setting.album}/${REFUSED}/${CLASH}`);
  await rename(clashing, path.join(path.dirname(clashing), RENAMED));

  // And packed from the line, with nothing else to find: the drop's pages and
  // the renamed file, and not the photograph, which is an Entry already.
  await openActivity(page);
  await line.getByRole('button', { name: 'pack again' }).click();
  for (const name of [...pages, RENAMED]) {
    await expect(stateIcon(page, name)).toHaveAccessibleName(ON_THIS_DEVICE, { timeout: FREEZE_MS });
  }
  await expect(
    page.getByText(new RegExp(`packed ${pages.length + 1} files of .*${REFUSED}`)),
  ).toBeVisible();
  await expect(rowsNamed(page, [RENAMED, BESIDE])).toHaveCount(2);
  await shot(page, '02-packed-once-the-file-was-renamed');
});
