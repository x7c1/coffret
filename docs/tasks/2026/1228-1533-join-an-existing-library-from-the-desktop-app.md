---
status: completed
pipeline_phase: null
plan: null
base_ref: feat/join-from-the-app
perspectives: [rust-module-structure, completeness, clarity]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1228-1533-join-an-existing-library-from-the-desktop-app
created_at: 2026-12-28T15:33:18Z
updated_at: 2026-12-28T16:44:27Z
---

# feat(desktop): join an existing Library from the app's own window

## Overview

A device that holds no Library cannot be used from the desktop app alone. The
Passphrase window says "There is no Library on this device." and stops, and
the only way on is to build the `coffret` command line from a checkout and run
`coffret join`. Let the app do it: where the device holds no Library, the
window offers a form that joins one kept in Google Drive, and the app opens
the explorer on it once the join has ended.

**The flow is shared, not copied.** `coffret_device::join_library`
(`backend/crates/apps/coffret-device/src/join_library/`) already does the
whole of a join and is told its secrets and handed the consent page's URL
through callbacks. `backend/crates/apps/coffret-cli/src/join.rs` is one caller;
the desktop core becomes the other. Change that flow only where being called
from the app needs it, such as cancellation, and keep the command line's
behaviour as it is.

**The secrets stay in the app's own window.** The form is served by the
Passphrase door (`backend/crates/apps/coffret-desktop-core/src/door/`), behind
its fences and tokens (LA-22 to LA-25), and never by the explorer's page. The
Recovery Code is read from the request's body straight into a type that wipes
its bytes when dropped, as `EnteredPassphrase` is, with no copy outside it; that
type joins the secret-bearing inventory (DK-7) and is asserted as
`EnteredPassphrase` is. It is bounded in length as DK-10 says. Both secrets are
entered masked. The OAuth client secret is configuration rather than a secret
of the Library, but it is masked too, and neither logged nor repeated.

**What the form asks for:**

- the Library's folder in Drive, as the folder's address copied from the
  browser (`https://drive.google.com/drive/folders/<id>`, also with `/u/<n>/`
  in it or a query after it) or as the bare ID; anything else is refused before
  a secret is spent
- the OAuth client ID, and its client secret where it has one
- the Recovery Code
- a new Passphrase for this device, twice; the two have to agree

A malformed Recovery Code is refused before the consent page is opened, which
is the order `join_library` already works in.

**The consent takes minutes, so the submission does not wait for it.** The
door takes a submission, answers at once that the join has begun, and the page
asks where it stands: waiting for the consent, joining, ended, or refused with
one sentence that names no path. The consent page opens in the system browser
through the shell. As LA-25 has it, the event that tells the shell so carries
no URL, and the shell asks for the URL through a call of its own; it opens
nothing but an `https` URL. While the join waits, the window can open that page
again and can cancel. A cancelled, refused or timed-out join leaves nothing on
the device, neither a Library nor an account nor a staging directory, and the
form can be submitted again without typing the folder and the client again.
The secrets are typed again, since the fields are emptied after every
submission.

**When the join ends, the Library is opened** with the Passphrase just chosen,
without asking for it again, along the path a submission in the open mode
takes. Where the join succeeded and only the opening failed, the window says so
and falls back to the ordinary Passphrase form, now listing the Library. Where
the folder held nothing of a Library yet (`FoundOnStorage::NothingYet`), the
person is told, as the command line tells them.

**States the join can be asked for in:**

- no Library on the device: the form is offered
- a Library already on the device: the ordinary Passphrase form, unchanged,
  and a join submitted to the door is refused
- a join already under way: a second submission is refused
- the window closed, or the app quit, while a join is under way: the join is
  cancelled as above
- the window opened again after that: the form, afresh

Out of scope: joining a second Library on a device that holds one, creating a
Library, joining one kept in S3 from the app, and finding the folder without
being given it. The command line keeps doing the first three.

**The rules and the guides follow.** Extend the loopback-access rules on the
door (LA-22 to LA-25) and the device-key-custody rules on what a secret is
taken from (DK-7, DK-10) to say what the door now takes and answers, with their
tests cited as the repository does. `docs/guides/install/README.md` says the
app does not join a Library, and has to say that it does and how, including
that the folder's address and the OAuth client are needed; correct any other
document that says the same.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] With no Library on the device the door describes the join form, and with
      one it describes the ordinary Passphrase form; a join submitted while a
      Library is on the device, or while another join is under way, is refused.
- [x] A folder address in each of the forms above and a bare ID come to the same
      folder ID, and anything else is refused before the Recovery Code is used.
- [x] A malformed or over-long Recovery Code, and two Passphrases that differ,
      are refused without the consent page being asked for, and no refusal
      repeats what was entered.
- [x] Over a stubbed Drive, a join submitted to the door asks for the consent,
      reports each state it passes through, leaves the Library on the device and
      opens it without the Passphrase being asked for again.
- [x] A join that is cancelled, refused at the consent, or ended by its window
      closing leaves no Library, account or staging directory behind, and a
      later join succeeds.
- [x] The type the Recovery Code is read into wipes its bytes when dropped and
      is not `Clone`.
- [x] No event and no log line of a join carries the consent page's URL, the
      Recovery Code, the Passphrase, the client secret or a door token.
- [x] The shell opens the consent page in the system browser when the core says
      one is waiting, and opens nothing that is not `https`.

### Before merge (verified outside the check command)

- [x] On this pull request's CI, the desktop app's journey
      (`frontend/packages/apps/e2e/electron/`) starts the app over an empty state
      directory, sees the join form, and sees a malformed Recovery Code refused.
