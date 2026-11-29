---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make s3-store-it'
assignee: null
branch: task/1129-0020-keep-container-envelopes-on-the-device
created_at: 2026-11-29T00:20:41Z
updated_at: 2026-11-29T01:45:36Z
---

# feat(keyring): keep each Container's envelope in the device's Index

## Overview

To open a Container, fetch reads the key table of the committed Keyring
generation from Storage (a replica holds every Container's Key Envelope,
spec KL-6, FM-14). A device therefore reads the whole Keyring from Storage
whenever it fetches after another device has committed, and that read grows
with the number of Containers in the Library. The envelopes are sealed under
a key derived from the Master Key (FM-14), so keeping them on the device adds
no plaintext key material.

This change has the device keep, in its Index, the Key Envelope of each
current Container, and has fetch open Containers with the envelope it keeps.
The Keyring on Storage keeps its present format: nothing about the replicas,
their names, the Journal record or the Index Snapshot changes, and the
commit still writes and checks the replicas as it does today.

1. **An Index table of envelopes.** A device-local table keyed by Container
   ID holding the Key Envelope (or the key-lost marker, KL-17) and the
   Keyring generation and `master_key_epoch` it was taken from. It is
   device state like `folder_totals`: not in Storage, not in the Index
   Snapshot. Add it with a schema migration (the next version after the
   current one); an existing Index starts with the table empty.
2. **Who fills it.** Catch-up and restore, which already read the committed
   generation's key table, write the envelopes of the current Containers
   into the table and drop the rows of Containers that are no longer
   current, in the same transaction that applies the catalog change, so the
   table never names a generation the catalog has not reached. A commit made
   on this device writes the envelopes of the Containers it added. Master
   Key rotation (a new `master_key_epoch`) replaces every row.
3. **Fetch uses it.** Fetch opens a Container with the envelope in the
   table and does not read the key table from Storage. Where the table has
   no row for a current Container (an Index that was migrated and has not
   caught up since), fetch reads the key table as it does today and fills
   the missing rows, so a device is never left unable to fetch.
4. **The rule.** Write it into `docs/spec/keyring-lifecycle/` as a KL rule
   (and the Index concept doc): a device keeps the envelope of each current
   Container, taken from a committed generation, and fetch opens a Container
   with the envelope it keeps; the replicas on Storage stay the copies that
   restore and repair rely on (KL-6, KL-11, KL-13). Do not change what any
   existing KL, CK, RV or FM rule says a commit, restore or repair does.

Out of scope: dividing the Keyring into segments, the Storage format, the
pre-commit check of the replicas, and `prune`.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] After catch-up, a fetch of a Container committed by another device
      reads no Keyring replica from Storage (a test with a store that
      counts or refuses reads of `key-` objects during fetch).
- [x] The table is filled by catch-up, restore and a local commit, its rows
      for removed Containers are dropped, and Master Key rotation replaces
      them; tests at the Index layer and through the commit, catch-up and
      restore conformance cases.
- [x] An Index migrated from the previous schema, with the table empty, can
      still fetch: fetch falls back to the key table and fills the rows, and
      the next fetch reads no replica.
- [x] A key-lost marker in the committed generation is kept as such, and
      fetch reports the Container as key-lost exactly as it does today
      (KL-17).
- [x] The new KL rule exists in `docs/spec/keyring-lifecycle/README.md`
      and the spec check passes (`make check` runs it).
