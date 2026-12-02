# Concepts

Coffret is a personal, end-to-end-encrypted file library. It encrypts folders
(family photo albums, scanned books) on the user's own machine, stores only
ciphertext on a third-party storage service (Google Drive first), and serves
the files back for fast local browsing. The storage provider never sees
plaintext, file names, or folder structure.

This directory defines the product's shared vocabulary. Each subdirectory
defines one Domain Model; documentation and code use these names in the sense
defined here. Behavioral rules — the procedures, verifications, and
parameters needed to build the system correctly — live in the normative
[specification register](../spec/), which the concept documents cite by
rule ID as plain text — an ID like `KL-3` is a unique token resolved by
searching the repository, wherever the rule is defined.

## Concept Map

The user's files form a [Library](library/), which each device lays out over
its own folders through [mappings](mapping/) of its own.
[Storage Objects](storage-object/) are the encrypted objects that represent
that Library on [Storage](storage/).
User files are packaged into [Containers](container/), each holding one or more
[Entries](container/entry/) that record their canonical
[Entry Paths](entry-path/), and uploaded under opaque names. A one-time
`freeze` operation gathers the local files in a folder that are
[eligible](pack/#domain-rules) for packing, sorts them by
Entry Path, and cuts them into target-sized segments, each stored as a
[Pack](pack/); regrouping existing Packs is a separate repack or compaction
operation. A book or an album is simply a folder, opened by reading, from the
distinct Packs that hold its current Entries, the fixed-length
[parcels](container/#domain-rules) those Entries overlap.

All encryption hangs off a single [Master Key](master-key/): each Container
is encrypted with its own [Container Key](container/container-key/), which
travels as a [Key Envelope](key-envelope/) — its wrapped form — owned by the
[Keyring](keyring/) on Storage. If the committed control state has no
reachable envelope for a current Container, the Keyring records a key-lost
marker in its place. Rotating the Master Key re-wraps every current Key
Envelope under a new Master Key epoch and permanently deletes the old epoch's
control objects, but never rewrites the data Containers (spec: MR-1). A
key-lost marker has no envelope to re-wrap, so it carries over unchanged. On a
device, the Master Key is protected by a
[Passphrase](passphrase/); across devices and disasters, it is carried by a
[Recovery Code](recovery-code/).

Which Containers are current is tracked by control Storage Objects, not by
Containers themselves. Each batch — the unit a [Journal](journal/) commits all
at once or not at all — appends a Journal record listing the Containers it
added and removed and, in the same commit, the [Keyring](keyring/) segments
it added and removed, so that the live segments' key tables together cover
exactly the resulting Container set. Replaying the Journal yields the current Container set, so even
an interrupted replacement or deletion is unambiguous. This committed shared
state is the [Catalog](catalog/). Locally, the [Index](index/) caches it beside
the device's own mappings, materialization records, and pending work. An
[Index Snapshot](index-snapshot/) checkpoints the Catalog and Journal position
without carrying those device-local records. Journal records and the
Index Snapshots that activate a new Master Key epoch form one chain rather
than two, stored under a single series of `head-<generation>` names, so that
the two kinds of successor compete for one place and only one of the writers
starting from a head succeeds (spec: FM-12, CP-2). Journal records, Keyrings,
and Index Snapshots are encrypted directly with
[purpose keys](purpose-key/) derived from the Master Key, so recovery can
open them without a Key Envelope. The same derivation also seals state that
stays on a device, such as the account-cache key envelope through which a
Library opens the grant its device keeps for a Storage account. That envelope
is not a Key Envelope: it is device-local, and
[Storage](storage/#the-grant-on-a-device) defines it.
Restoring the Catalog requires either complete unpruned Journal history or a
valid checkpoint and every later Journal record. Once covered history has been
pruned, a surviving checkpoint is the required baseline. Without the
necessary control state, coffret can still **salvage**: present decryptable
Container contents without proving which Containers are current (see
[Journal](journal/#domain-rules); spec: RV-1, RV-4).

## Domain Models

- [Library](library/) — a set of files a user entrusts to coffret, and the
  scope every other concept lives in
- [Storage Object](storage-object/) — any encrypted object coffret keeps on
  Storage
- [Container](container/) — a self-describing Storage Object holding user data
  - [Entry](container/entry/) — one stored representation of a file inside a
    Container
  - [Container Key](container/container-key/) — the key unique to one Container
- [Entry Path](entry-path/) — a canonical position in a Library's logical
  namespace
- [Mapping](mapping/) — a device's record that one of its folders holds one
  part of a Library
- [Pack](pack/) — a pack-policy-managed Container holding a path-ordered
  segment
- [Storage](storage/) — the remote object store holding Storage Objects
- [Master Key](master-key/) — the single root secret of a Library
- [Passphrase](passphrase/) — protects the Master Key on a device
- [Recovery Code](recovery-code/) — carries the Master Key across devices
- [Purpose Key](purpose-key/) — a Master-Key-derived key used for exactly
  one job
- [Key Envelope](key-envelope/) — a Container Key wrapped under the Master
  Key
- [Keyring](keyring/) — maps every current Container to its Key Envelope or
  key-lost status
- [Journal](journal/) — the control-object log of Container additions and
  removals on Storage
- [Catalog](catalog/) — the committed description of the Library
- [Index](index/) — the cached Catalog and device-local records
- [Index Snapshot](index-snapshot/) — a control object containing an uploaded
  Catalog checkpoint and its Journal position

## Document Format

Each concept document follows one skeleton: **Definition**, optional
**Examples** and **Collocations**, **Domain Rules**, and
**Related Concepts**, with an optional **Mental Model** between Definition
and Examples.

Writing conventions:

- The Definition states why the concept exists — what would break or become
  indistinguishable without it.
- When a concept has a non-trivial lifecycle, a **Mental Model** section
  presents it once, as a compact state table or diagram; the Domain Rules
  then read as consequences of that model (see [Keyring](keyring/) for the
  reference example).
- The litmus test for a Domain Rule: it stays in the concept document only if
  changing it would change what the term means or what a user can rely on —
  guarantees and their limits. A procedure, verification, or parameter needed
  only to build the system correctly belongs in the
  [specification register](../spec/); the concept document keeps at most a
  one-sentence summary citing the spec rule IDs as plain text.
- One rule per bullet, at most two sentences; caveats become sub-bullets.
- Every non-obvious rule carries one clause of why — what breaks otherwise.
- No defensive negations: instead of correcting a misreading after the fact
  ("X does not imply Y"), structure the Definition or Mental Model so the
  misreading cannot arise.
