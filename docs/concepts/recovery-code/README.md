# Recovery Code

## Definition

**Recovery Code** is a human-transcribable encoding of the
[Master Key](../master-key/) — something the user can print or write down on
paper. It serves two purposes: the canonical backup of the Master Key, and
the way the Master Key is carried to a new device. Its encoding carries the
Master Key epoch as well as the key, so the epoch in the code identifies
which control objects on [Storage](../storage/) that key opens.

Its form is one short checksummed string, printed in groups so it can be
copied by hand and typed back (spec: KD-11).

It is not an identity check or a password-reset token: anyone who has the code
has the Master Key it carries and does not need a device's Passphrase.

## Examples

- Entering the code on a new device from a script, which hands both secrets
  over on standard input in the order `join` reads them. No name is given: the
  Library's name is its own, and `join` reads it from the Library once the code
  has opened it:

  ```console
  $ { printf '%s\n' "$RECOVERY_CODE"; printf '%s\n' "$NEW_PASSPHRASE"; } |
      coffret join --recovery-code-stdin --passphrase-stdin \
        --s3 --bucket example --prefix archive/coffret-0123456789abcdef/
  ```

- Joining a Library in Google Drive with the code and an OAuth client of the
  Cloud project it was created through, and no folder: the code finds the Library
  in the account.

  ```console
  $ coffret join --drive --client-id "$CLIENT_ID"
  ```

## Collocations

- print / write down (a Recovery Code)
- restore (the Master Key from a Recovery Code)
- enter (a Recovery Code on a new device)

## Domain Rules

- A Recovery Code backs up the **Master Key**; [Storage](../storage/) holds
  the [Library](../library/)'s data. A restore draws on both — the code
  supplies the key, and Storage must still supply the required control state,
  Key Envelopes, and Containers. The code cannot recreate anything missing
  from Storage.
- A Recovery Code alone contains no Library files. Someone who has both the
  code and access to the matching Storage can open its control state and every
  current Container that still has a reachable Key Envelope; a key-lost
  Container stays unreadable (spec: RV-2, RV-3, RV-7).
- A code carries no Library ID, and a device that holds nothing else still
  finds the Library: it lists the `coffret-` names at the
  [Storage](../storage/) location it is pointed at and keeps the one whose
  [Keyring](../keyring/) authenticates under the code's Master Key — the key
  is what says which folder is this Library's. The folder's name is what that
  listing looks for, so a user does not rename the folder: a renamed one is not
  found (spec: FM-18, KL-1, RV-3).
  - `coffret join --drive` and the desktop app find a Library in Google Drive
    this way, unless the command is given its folder. In S3 the prefix is always
    given.
  - Where the folder or the prefix is given, a code that does not open the
    Keyring there is refused: it is another Library's, or one written before the
    Master Key was rotated.
- The code must be kept secret like the Master Key itself. A photograph or
  text copy is enough to use it, so it should be kept separately from Storage
  access where practical.
- Entering a code does not record it. `coffret join` asks for it at a
  non-echoing terminal prompt and takes no code as a command-line argument, so
  what was entered becomes part of neither shell history nor the process's
  argument list (spec: DK-10).
  - The desktop app asks for it in a masked field of its Passphrase window, on
    a device that holds no Library yet. It goes from there to the app's core
    without passing through anything that keeps it (spec: LA-50, DK-7).
  - A script selects `--recovery-code-stdin` explicitly to hand the code over
    on standard input, which reads one line and refuses one too long to be a
    code. When `--passphrase-stdin` is selected too, standard input contains
    the Recovery Code on the first line and this device's new Passphrase on
    the second.
- A code is a form the Master Key takes, not a thing kept anywhere. Nothing
  stores one: a device holds the key as its Passphrase-protected stored form,
  and the code is written out of that whenever it is asked for. So losing the
  printout is not losing the code, as long as one device still holds the
  Library and that device's Passphrase is known — it is losing every device
  copy *and* every printed code that is final.
- A code is either read exactly or refused. Every check a reader makes —
  case, separator, prefix, alphabet, checksum, length, padding, version,
  epoch — either passes or ends the read with the reason it failed, and a
  code that fails any of them yields no key material at all (spec: KD-11). So
  a mistyped character cannot quietly become a different Master Key, and a
  device that accepted a code holds the key the code was written from. What
  the checksum cannot tell anyone is whether the code was *the right one*: a
  valid code for another Library reads perfectly and opens nothing on this
  one.
- Spacing is not part of the code. It is printed in groups to be copied by
  hand, and a reader strips whitespace and hyphens before anything else, so
  how the user broke the string up never decides whether it works.
- If a code may have leaked, Master Key rotation replaces it. The old code
  cannot open new-epoch control objects, but it remains useful with old-epoch
  control objects until they are permanently deleted. Rotation cannot
  invalidate copies of those objects that someone already kept (spec: MR-3).
- Devices are added by entering the Recovery Code; keys are never distributed
  over the network.
- Master Key rotation creates a new Recovery Code for the new epoch. Devices
  holding the previous Master Key must be enrolled again with that code
  (spec: MR-4).

## Related Concepts

- [Master Key](../master-key/) — what a Recovery Code encodes
- [Specification register](../../spec/) — the behavioral rules cited by ID
