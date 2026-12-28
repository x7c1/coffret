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
branch: task/1228-1701-find-the-library-to-join-from-the-recovery-code
created_at: 2026-12-28T17:01:23Z
updated_at: 2026-12-28T18:24:16Z
---

# feat(desktop): find the Library to join from the Recovery Code

## Overview

Joining a Library from the desktop app asks for the address of the Library's
folder in Google Drive, which a person has to go and copy out of the browser.
The Recovery Code is enough to find it: a device holding nothing but the code
lists the `coffret-*` folders and keeps the one whose Keyring authenticates
under that code's Master Key (FM-18, KL-1, RV-3). Do that, so that the form
asks for the OAuth client, the Recovery Code and a new Passphrase, and for no
folder.

**What is listed.** The folders the grant reaches whose name is `coffret-`
followed by a Library ID, wherever they sit in the account, following every page
and leaving out what is in the trash. The grant's one permission reaches only
what this application created (SA-3), so nothing else of the person's is seen,
and no wider permission is asked for.

**How the Library is told from the others.** By its Keyring opening under the
Recovery Code's Master Key, never by its name, its age or its being the only
folder there. The outcomes are:

- one folder's Keyring opens: that Library is joined
- none opens, though there are folders: refused, saying that no Library of
  this account opens with this Recovery Code, and that the code may be
  another Library's or the account another one
- there are no folders at all: refused, saying that this client sees no Library
  in the account, and that the client has to be the one the Library was
  created with
- a folder could not be read, so that it cannot be said whether it is the
  one: the join is refused as a failure to reach Drive rather than as "none
  opens", unless another folder's Keyring opened

A folder holding no Keyring yet is not a match and is no failure.

**The address stays as a way round.** The form keeps the folder's address as an
optional field, out of the way of the ordinary path, for an account where the
listing does not show the folder. A join given a folder does not list.

**A Recovery Code of another Library is refused.** Today a join given a folder
and a well-formed Recovery Code of a different Library succeeds, leaving on the
device a Library that cannot be opened, and the app then no longer offers the
form. The shared join refuses it, from the app and from the command line alike,
where the Library's Keyring is there and does not open under the code, and
leaves nothing on the device. A folder that holds nothing of a Library yet is
still joined and reported as it is now, since nothing there can contradict the
code.

**The command line** keeps taking `--folder-id`, and may leave it out to have
the Library found the same way. Its other behaviour is unchanged.

The search belongs to the shared flow in `coffret-device`
(`backend/crates/apps/coffret-device/src/join_library/`) with the listing in
the Drive gateway, not to the desktop core. The doc comments there that say
finding a Library from the Recovery Code does not exist yet are to say what now
does. The spec, the concept documents and the guides that say how a Library is
joined follow, and so does the Electron journey's reading of the form.

Out of scope: finding a Library kept in S3, and joining a second Library from
the app.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] Over a stubbed Drive holding several Libraries' folders, a join given no
      folder takes the one whose Keyring opens under the Recovery Code, whichever
      place it has in the listing and on whichever page.
- [x] Each of the other outcomes above is refused with a sentence of its own,
      which carries no folder ID and no Recovery Code, and leaves nothing on the
      device.
- [x] The listing asks for folders that are not in the trash, and a name that is
      not `coffret-` and a Library ID is passed over.
- [x] A join given a folder makes no listing across the account.
- [x] A join given a folder and another Library's Recovery Code is refused and
      leaves nothing on the device; a folder holding nothing yet is still joined.
- [x] The app's form can be submitted without a folder, and the join it starts
      opens the Library as one given a folder does.

### Before merge (verified outside the check command)

- [ ] On this pull request's CI, the desktop app's journey sees the join form
      offered with no folder required.
