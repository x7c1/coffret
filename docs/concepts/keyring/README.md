# Keyring

## Definition

**Keyring** is the control [Storage Object](../storage-object/) that records
the key status of every current [Container](../container/). Its **key
table** maps each one either to the [Key Envelope](../key-envelope/) needed to
open it or to an explicit **key-lost marker** when the committed control state
has no reachable envelope for it. Keeping envelopes outside Containers lets
[Master Key](../master-key/) rotation rewrite only compact control objects,
not every Container. Because Container Keys cannot be derived from the other
persisted Storage state, the Keyring is stored as several replicas.

## Mental Model

### Segments

The Keyring is a set of **segments** (spec: FM-17, KL-20). A segment is one
Keyring generation — stored, named and replicated as every generation is —
that holds the elements of the Containers one commit added, rather than of
every current Container. The segments the committed control state names are
the **live** segments, and the Library's key table is their union: every
current Container is mapped by exactly one live segment. A segment is never
rewritten to drop a Container that left the current set; that element simply
stops mattering. A commit therefore writes and reads back only what it added,
not the whole key table, and a commit that adds no Container writes no
Keyring object unless a segment lost every replica or a replica needs
repair (spec: FM-15, KL-13). A segment that has come to hold more elements of
departed Containers than of current ones is **rebuilt** into a new segment
of its current elements, and once too many **small** segments are live the
smallest of them are **merged** into one; either is
carried by the record of a commit that adds a Container, which adds the new
segment and removes the ones it replaces (spec: FM-15, FM-17). One commit
carries over about a segment's worth of elements from what it rebuilds and
merges, so the rest wait for later commits. Until such a commit, a stale
segment stays live.

A [Journal](../journal/) record says which segments its commit **added** and
which it **removed**, and an [Index Snapshot](../index-snapshot/) lists the
live ones. A commit replaces a segment by adding one and removing the other in
the same record: that is how a Container's envelope becomes a key-lost marker,
and how a segment that lost every replica is written again (spec: FM-15). A
generation written before segments existed holds every Container of the
Library at the time, and is a live segment like any other; nothing has to
split it.

### Generations and replicas

One logical Keyring **generation** is stored as a **replica set** of several
independently encrypted objects. Every replica carries the generation's
complete key table — for a segment, its own elements: each Container it
covers to its Key Envelope, or to an explicit key-lost marker when the
committed control state has no reachable envelope for it (spec: KL-7). Reading therefore needs just one valid committed
replica — the count adds redundancy, never a quorum (spec: KL-6). Every
generation belongs to one Master Key epoch; its number runs across epochs
without restarting. A Library's first generation is written when the Library
is created, with an empty key table, and is the first segment its first head
adds (spec: CP-2, FM-13).

A generation is **superseded** once a later one of the same epoch is
committed and complete and it is no longer a live segment. Nothing current
needs it any more — every current Container is mapped by a live segment
(spec: KL-7) — but the Journal records that named it still do, so it stays
until those records go. `prune` removes them and then moves every replica of
each generation up to the newest live segment its checkpoint records, other
than the live segments themselves — below the oldest live one, or a segment a
record removed between or above them — to the provider's trash; there is no
number of older generations kept back and no grace period (spec: KL-18). A
superseded generation is never repaired: a device repairs only the live
segments of its head once it has caught up (spec: KL-13).

### Keyring commitment

Four values identify one replica set exactly. Together they are its
**Keyring commitment**:

- the Master Key epoch the generation belongs to
- the generation's number, which runs across epochs without restarting
- the replica count the generation was written with
- the **set digest**: a short fixed-size fingerprint computed from the
  key table, which comes out different if any element of the table changes

The digest is what lets a commitment name the set's exact contents rather
than just its place in the numbering, so two candidates sharing a generation
are never confused. One key table has exactly one encoding and therefore one
digest, whichever device wrote it (spec: FM-17).

### State

A Container's **key status** is the one thing the committed key table records
for it: either the [Key Envelope](../key-envelope/) that opens it or the
explicit key-lost marker. A current Container is therefore never merely absent
from the key table (spec: KL-7). Each element of the key table names one
current Container and its key status.

A replica is one independently encrypted object carrying a generation's
complete key table. The replica-level property:

- A replica is **valid** when it decrypts and authenticates and its metadata
  and payload are internally consistent
  (spec: KL-1).

A replica set has two separate properties: whether it has been selected as
committed, and how many valid replicas are available. Their useful
combinations are
(spec: KL-2, KL-3, KL-4, KL-5, RV-7):

| Name | Selected as committed? | Valid replicas | Meaning |
| --- | --- | --- | --- |
| partial candidate | no | fewer than declared | preparation has not finished |
| complete candidate | no | every declared replica | ready, but not authoritative |
| committed complete | yes | every declared replica | authoritative and fully replicated |
| committed degraded | yes | at least one, but fewer than declared | readable, but redundancy needs repair |
| Keyring loss | yes | none | unreadable and not repairable from Storage alone |

A degraded set is repaired automatically, and the device that repairs it is
the one about to write. Before it writes a segment of its own, a commit
confirms from the listing of the control objects that every replica of every
live segment is there, reading only the ones it has not already read under
the digest the provider now lists them with, rewrites the positions that are
missing or unreadable from a surviving replica, and confirms each by reading
it back (spec: KL-11, KL-13, KL-14). A segment that lost every replica has
nothing to rewrite it from; a device that keeps its current envelopes
replaces it with a segment of them, and one that does not refuses the write
(spec: KL-16). A position whose object Storage
would not hand over is not among them: nothing about that object is known, so
it is not known to be lost and nothing is written over it — and the set is
still short of a valid replica there.

When the repair cannot complete, whichever way, the write it was gating is
refused and nothing is committed, while reads and restores go on from the
replicas that survive; the next write examines the set and repairs it afresh
(spec: KL-16). Reading never repairs — a restore or a fetch steps over what
it cannot read and carries on (spec: RV-2) — because a repair is a write, and
a run asked only to hand files over does not make one.

A device keeps, in its [Index](../index/), what the live segments its
checkpoint names map each current Container to, so a fetch opens a Container
with the envelope it keeps and reads the Keyring only where it keeps none. That
copy is a cache of one committed replica: the replicas on Storage stay what a
restore and a repair read, and a commit reads them too except for a segment
that lost every replica, whose current elements only this copy still names
(spec: KL-16, KL-19).

Neither the loss nor the repair is ever silent: a run reports every position it
put back, whether it commits or fails after the repair, and a write the gate
refuses reports them on the refusal that stops it (spec: KL-15). What such a
report carries — the positions a run found short of a valid replica, and the
ones it put back — is a **health event**: news about the committed set that
reaches the person who asked for the run, beside the run's own outcome,
whatever a diagnostic event also records of it. A run that found the set whole
and put nothing back has none to tell. A run that found the set short and
reached no commit at all — one that only reads, or one that stopped before it
wrote — still says the set is short and awaits a writer, so the finding does
not wait on the run that made it succeeding. A run of any kind — sync, freeze,
or the [explorer](../library/#browsing-surface)'s fill — reports its health
event among its findings, as one nobody has to act on; a set left short is said
again by each later run that reads through it until a writer repairs it. A
fetch that opens its Containers with the envelopes the device keeps reads no
replica, so it has nothing to say about the set: a replica lost since the last
read is said by the next run that reads the set — a catch-up that moves the
catalog, the examination before a commit, a restore, or a fetch that has to
read the Keyring (spec: KL-15, KL-19).

A run knows the set only through what it read, so its report keeps what it
found apart from what is so. **Short** is a run's finding: the set is short,
to that run, at every position where the run found no valid replica — one
missing or unreadable, and one Storage would not hand over alike.
**Degraded** is the set's own state, the row of the table above: fewer of its
declared replicas are valid (spec: KL-5). A run reports the set degraded only
where it established a loss. A position Storage would not hand over may hold
a perfectly valid replica, so a run whose every stepped-over position was one
of those reports that whether the set is degraded is not established
(spec: KL-15). A short set gates a write either way: the write needs the set
shown complete, which a position nobody could read does not show
(spec: KL-2, KL-11).

Keyring loss is different: with no surviving valid replica, ordinary repair
has nothing to copy. It needs a rebuild from **authenticated local key
material** — Container Keys a device still holds and can verify as genuine,
such as decrypted Container Keys it cached — where any survives
(spec: RV-7, RV-8).

Commitment is a selection: an ordinary [Journal](../journal/) commit makes
it, and so does the activation of a new [Master Key](../master-key/) epoch,
which consumes the same [commit slot](../journal/#mental-model)
(spec: KL-3). A valid replica is one good object; a complete set has all of
its declared replicas. Neither fact says
that a commit selected the set. That split is why a complete candidate still
needs a commit to matter, and why an interrupted upload leaves a partial
candidate rather than a degraded Keyring.

## Examples

- A [Library](../library/) of ten thousand Containers has a Keyring payload
  of roughly 1 MB; the initial three-replica policy stores roughly 3 MB
- If an attacker photographs a [Recovery Code](../recovery-code/) — a paper
  backup — but has not yet reached Storage, the leak is neutralized by
  activating a new epoch and permanently deleting every reachable old-epoch
  Keyring, Journal record, and [Index Snapshot](../index-snapshot/). Copies
  already retained by an attacker or the Storage provider cannot be
  invalidated by rotation

## Collocations

- rewrite (the Keyring when rotating the Master Key)
- rewrite (a missing or unreadable replica position, from a surviving replica
  of the committed set, during repair) — set against the rewrite above: that
  one writes the Keyring afresh for a new Master Key epoch, while this one puts
  back the committed generation as it already was, inventing nothing and
  deleting nothing (spec: KL-13, KL-14, KL-15)
- prepare (a segment for the Containers a commit adds; the post-commit key
  table is the union of the live segments once the record is applied)
- add, remove (a segment, in the record of the commit that does so)
- replicate (each segment a commit adds — a Keyring generation of its own —
  before the Journal commit whose record adds it to the live segments)
  (spec: KL-3, FM-15)
- replace (a live segment, by removing it and adding another in one record:
  the segment holding a Container whose envelope becomes a key-lost marker,
  and a segment that lost every replica, which a device that keeps its current
  envelopes replaces with a segment of them) (spec: KL-7, KL-16, FM-15)
- examine (the live segments' replica sets, on every commit, to learn which
  positions a valid replica no longer stands at — reading only those whose
  listed digest is not the one a read verified)
- merge (the smallest small live segments into one), rebuild (a mostly stale
  segment out of its current elements) — each in the record of a commit that
  adds a Container, which adds the new segment and removes what it merged or
  rebuilt (spec: FM-15, FM-17)
- rebuild (a new complete Keyring generation after Keyring loss, from
  authenticated local key material) — set against the rebuild above: that one
  carries a stale segment's current elements, read from its own replicas, into
  a new segment, while this one writes envelopes out of key material held
  outside Storage, because no replica survives to read (spec: RV-8)
- repair (a degraded committed replica set, before the commit that would
  otherwise write past it)
- supersede (a generation, once a later one of the same epoch is committed
  and complete and it is no longer a live segment: one below the oldest live
  segment, or a segment a record removed) (spec: KL-18)
- dispose of (the superseded generations, during `prune`, to the provider's
  trash)
- fetch (the Keyring first, when recovering)

## Domain Rules

- The committed Keyring maps every current Container and no other, so every
  current Container either opens through its envelope or is visibly recorded
  as key-lost — never silently unreadable (spec: KL-7). Across live segments
  that means exactly once: two segments mapping one current Container are
  refused, and an element a segment keeps for a Container no longer current is
  no part of the key table (spec: KL-20).
- A Library whose committed Keyring cannot be made complete again accepts no
  further writes until it can: a device about to write repairs the set first,
  and a repair it cannot finish refuses that write outright, while reads and
  restores go on from the replicas that survive (spec: KL-11, KL-16).
- A replica's name is recognizable, so recovery finds the Keyring before any
  Index exists (spec: FM-12). What the provider still sees despite the
  encrypted, size-padded payload is listed under
  [Storage Object](../storage-object/).
- Losing every Storage object that carries a current Container's envelope
  loses access to that Container's content from the Master Key and ciphertext
  alone. Only authenticated local key material can recreate that Container's
  envelope; a surviving local file can instead recover the content by
  replacing the Container through `update`. This is the accepted price of
  cheap rotation.
  - The replica count protects against object-level loss within one Storage
    account, not loss of the Storage account itself.
  - The affected Containers remain current with unreadable ciphertext, recorded with key-lost
    markers until authenticated local key material restores an envelope or a
    surviving local file replaces the Container. Only a committed removal or
    replacement takes them out of the current set (spec: RV-7, RV-8, KL-17).

## Related Concepts

- [Key Envelope](../key-envelope/) — what the Keyring collects
- [Journal](../journal/) — each record atomically adds and removes live
  segments, naming each segment it adds by its exact Keyring commitment
- [Master Key](../master-key/) — what rotation replaces
- [Storage](../storage/) — where the Keyring lives
- [Storage Object](../storage-object/) — the broader object category a
  Keyring belongs to
- [Specification register](../../spec/) — the behavioral rules cited by ID
