# Keyring Lifecycle

Rule prefix: `KL`. When a Keyring replica is valid, when a replica set is
complete, committed, or degraded, what each state permits, and how a
degraded set is repaired — and what the Library's Keyring and its key table
are: the live segments and their union (KL-20).

A **Keyring generation** is one replica set, its payload one key table
(FM-17). The Library's **Keyring** is the set of generations its committed
control state names as **live segments** (FM-15, FM-16), and its **key
table** is their union, restricted to the current Containers. A generation
written before segments existed holds every Container of the Library at the
time, and is a live segment like any other while the committed control state
names it live (FM-17). The rules below that
speak of "the committed set" or "the committed generation" speak of each live
segment's replica set alike.

Concept background: [Keyring](../../concepts/keyring/),
[Key Envelope](../../concepts/key-envelope/).

## Rules

- **KL-1.** A replica is **valid** when it decrypts and authenticates
  successfully, its epoch, generation, replica position and count are internally
  consistent, and the `set_digest` its name carries (FM-12) is the digest of
  the canonical key table from Container IDs to Key Envelopes and key-lost
  markers (KL-7) in its payload (FM-17) — the whole key table of a generation
  written before segments, and its segment's elements otherwise (KL-20).
  *(Form: test)*
- **KL-2.** A replica set is **complete** when its valid replicas agree on
  one epoch, generation, replica count, and `set_digest`, and every replica
  position declared by that count is present exactly once. A candidate set can
  reach completeness before any commit selects it. The Keyring is complete
  when every live segment's set is (KL-20). *(Form: test)*
- **KL-3.** A replica set becomes **committed** only when a successful
  Journal commit or Master Key epoch activation selects its exact commitment
  tuple — `master_key_epoch`, generation, replica count, and `set_digest`
  (CP-10). A valid replica matching that tuple is a committed valid replica.
  A commit selects the tuples of the segments it adds (FM-15); a segment stays
  committed while it is live. *(Form: test)*
- **KL-4.** An ordinary Index Snapshot records a tuple that was already
  committed — a manifest, the tuples of the live segments (FM-16); after covered Journal records are pruned, the Snapshot preserves
  the evidence of that earlier selection. Placing a reference to a candidate
  set in a Snapshot leaves the candidate uncommitted. *(Form: test)*
- **KL-5.** A committed replica set with at least one valid replica but fewer
  than the count its commitment selected is **degraded**. Zero committed valid
  replicas is **Keyring loss** (RV-7), not degraded. An incomplete uncommitted
  set is a **partial candidate**, also distinct from degraded. *(Form: test)*
- **KL-6.** One committed valid replica contains the complete logical payload
  of its generation — of its segment, where the Keyring is segments (KL-20);
  the replica count provides redundancy against individual object loss and
  carries no quorum semantics. *(Form: test)*
- **KL-7.** At every successful commit or `prune` boundary, the committed
  Keyring maps every current Container and no non-current one — where the
  Keyring is segments, the live segments together map every current Container
  exactly once, and an element of a Container that is no longer current is no
  part of the key table (KL-20). Each is
  mapped either to its Key Envelope or to an explicit **key-lost marker**
  recording that the committed control state has no reachable envelope for
  it. The marker makes no claim about authenticated local key material outside
  Storage, which may later restore an envelope through RV-8. A Container is
  mapped by one live segment only, so recording its key as lost is a commit
  that replaces the segment holding it, as FM-15 spells. *(Form: test)*
- **KL-8.** A generation's commitment selects the replica count required for
  that generation; a newly prepared generation uses the current replica
  policy, whose initial value is three. *(Form: test)*
- **KL-9.** Replication is effective only within one generation: the
  envelopes a segment holds are protected only by that segment's replicas,
  never by another segment or by older generations still on Storage, which
  `prune` disposes of once superseded (KL-18). A segment that lost every
  replica is not re-materialized out of another generation; it is replaced
  under KL-16. *(Form: test)*
- **KL-10.** Every Keyring generation belongs to one `master_key_epoch`; the
  generation numbers the successive envelope sets across the Library's whole
  life and never restarts at a rotation, so a generation number is never
  reused and determines its epoch. *(Form: test; not yet implemented:
  generations across a Master Key rotation)*
- **KL-11.** Restore may use any one committed valid replica of each live
  segment. If at least one but fewer than the committed count remain, restore
  proceeds with the degraded set, but the set must be repaired to complete
  before another write, `prune`, or Master Key rotation. *(Form: test; not yet
  implemented: the repair before a `prune` or a Master Key rotation)*
  - Before each commit the writer confirms, from the control-object listing
    and never from a listing of the Containers, that every replica position of
    every live segment is present and valid (KL-1), and repairs the ones that
    are not (KL-13). A device records, for each replica it read and verified,
    the digest Storage reported for it in the listing it read it through; a
    position listed under that same digest holds the bytes that read back
    valid and is not read again. A position seen for the first time, one whose
    listed digest changed, one a merge or a rebuild of its segment needs
    (FM-17), and every position on a provider that reports no digest are read.
    The record is device state: nothing of it reaches Storage (CK-7), and
    losing it costs one read of each replica.
  - A freeze makes the same check before it scans, and repairs nothing: what
    it finds is reported (KL-15), and the repair is left to the check its
    commit makes, or to the next write where it commits nothing. The replicas
    it read and verified are recorded as the commit's check records them, so a
    set the device has verified costs the check no read of a replica; what the
    freeze reads beside it to learn key-lost markers is KL-19's.
- **KL-12.** A valid replica set with no reachable committed Journal record
  or Index Snapshot is treated as a suspected orphan; its disposal follows the
  orphan-cleanup rules (OC-2, OC-3, OC-4). A superseded generation (KL-18)
  is not an orphan: it was committed, and `prune` disposes of it under KL-18
  instead. *(Form: test; not yet implemented: disposing of an orphan set OC-3
  proves)*
- **KL-13.** Repair is automatic: whichever device finds the committed
  replica set degraded (KL-5) rewrites the missing replicas from any
  committed valid replica, restoring the full committed count. Repair only
  re-materializes the committed generation — it never invents state and
  never deletes anything. Repair rewrites only the live segments of the head
  the device stands at after it has caught up (CK-9); a device that finds
  replicas missing from an older generation catches up first and repairs
  nothing if that generation has been superseded (KL-18). *(Form: test)*
- **KL-14.** Replica objects are identified by generation and replica
  position — a generation belongs to exactly one epoch (KL-10) — and a replica
  at `(generation, set_digest, position)` has exactly one valid content: the
  canonical key table its digest binds (KL-1, KL-3). Two devices repairing the
  same replica therefore write the same key table under the same `set_digest`
  (FM-17); the stored objects still differ, each sealed with a random nonce of
  its own (FM-11), so what is identical is the content the digest covers and
  not the bytes on Storage. Repair is therefore an unconditional write and a
  duplicate is benign; there is no race whose loser needs reporting. On a
  Storage whose names are not unique a duplicate is a second object under the
  replica's name, beside a copy that did not read back valid or beside another
  repair's; a reader tries every object listed under the name, and the
  position is valid when any one of them reads back valid (KL-1), whatever
  order the listing gives them in. Repair confirms itself by reading the
  replica back, and what that read-back establishes is the replica's validity
  (KL-1) — not the exclusivity of the write, and not a byte comparison against
  what this device wrote.
  *(Form: test)*
  - Unlike a commit (CP-2), a repair has no shared reservation two devices
    could aim at, and needs none: exclusion matters where two writers would
    write *different* content, and here they cannot.
- **KL-15.** Replica loss and the repair performed are surfaced to the user
  as a health event, never silently, by a run that read the replica set: a
  catch-up that reads the committed Keyring (KL-19), the check before a
  commit or the one a freeze makes before it scans (KL-11), a restore, or a
  fetch that reads the key table because the device keeps no envelope it may
  use. A position the check showed valid by its listed digest alone was not
  read, and is reported as nothing. A fetch that opens its Containers with
  envelopes the device keeps (KL-19) reads no replica and so reports no loss;
  a loss that befell the set since the last read is surfaced by the next run
  that reads the replicas.
  *(Form: test)*
  - A run reports as loss only what a read established: a replica missing,
    or read and found invalid (KL-1). Of a position Storage would not hand
    over, it says loss there is not established, since the replica there may
    still be valid; a run that stepped over only such positions does not call
    the set degraded (KL-5).
  - A run that opens its Containers under a key table its process kept from
    an earlier read under the same live segments does not read the
    Keyring again, and carries the finding that earlier read made. A finding
    that the set was short is kept only until this process next catches up
    or runs a write (sync, rename, freeze, delete, repack); either one forgets
    it, so the next run reads the set again and reports only what that read
    finds.
  - A catch-up a device makes as a step of another flow rather than as a run of
    its own — the one a join ends with, or the one an open makes to read the
    Library's name from a catalog that holds none — keeps the entries it read
    (KL-19), so the fetches after it read no replica. What it found of the set
    is surfaced in that flow's own answer instead: the join's, and for an open,
    the first catch-up or fetch over the Library it opened, once. A write run
    over it reads the set itself (KL-11), so what the open found goes unsaid
    there rather than said after a repair may have mended it.
  - A repair keeps the commitment it had (KL-13, KL-14), so the commitment
    alone cannot tell a repaired set from the one a short finding was about.
    A key table read from a whole set may be reused across a catch-up that
    leaves the commitment unchanged.
- **KL-16.** If repair cannot complete — write failures, quota, permissions
  — the completeness gate holds unchanged: writes, `prune`, and Master Key
  rotation remain refused (KL-11), while reads and restore remain allowed
  from the surviving committed valid replicas. The failure is reported and
  retried; the gate is never partially relaxed. *(Form: test)*
  - A live segment no replica of which is valid, and none merely not handed
    over, has nothing to repair from. A writer standing at the head that can
    name the segment's current elements from the entries it keeps (KL-19)
    admits its commit by replacing the segment: the record removes the lost
    one and adds a segment carrying those elements (FM-15). A lost segment
    with no current element is removed with nothing in its place, unless it is
    the newest live one, which is replaced by a segment mapping nothing
    (FM-15). Where some current
    Container is mapped neither by an entry it keeps nor by a live segment it
    read, it cannot, and the commit is refused as Keyring loss (RV-7).
- **KL-17.** A current Container mapped to a key-lost marker by the committed
  Keyring remains current: nothing authorizes deleting its ciphertext, and it
  leaves the current set only through a genuine committed removal — the user
  deletes all of its Entries (PK-9), or `update` replaces it, for which a
  key-lost Container is always eligible while its local file survives (PK-11,
  PK-12), healing the loss. A deletion of only some of its Entries is refused
  for it, because keeping the others would need a read-modify-replace no
  device can perform (PK-10). *(Form: test)*
  - Healing the loss is no deposit by itself. A deposit is new content,
    decided by its hash (FM-15): a replacement re-encrypting local plaintext
    whose `hash` is the key-lost Entry's keeps that Entry's deposit time,
    whether `update` or `freeze` (PK-13) builds it, and only a replacement
    whose content differs is stamped with a new one.
- **KL-18.** A Keyring generation is **superseded** once a later generation
  of the same epoch is committed and complete (KL-2, KL-3) and it is no live
  segment. `prune` disposes of every replica of each generation up to the
  newest live segment its Snapshot records, other than the live segments
  themselves (CK-3, CK-5) — the generations below the oldest live one, and
  the segments a record removed between or above live ones
  (FM-15, KL-20) — after it has deleted the Journal records that Snapshot
  covers (CK-4, CK-6), and never of a live segment's. Disposal is a
  recoverable `trash`, the same removal `prune` applies to Journal records;
  only a Master Key rotation deletes Keyring replicas irreversibly (MR-3).
  *(Form: test; not yet implemented: disposal in a Library past its first
  epoch, which keeps every generation until rotation is implemented)*
  - The bound is the newest live segment, whatever the head's generation. A
    Keyring generation is the Keyring's own counter, apart from the head
    chain's (FM-13): a commit adds several segments or none. Every segment a
    record adds is numbered past the newest one live before it, and no
    record removes the newest live segment without adding a newer one
    (FM-15), so the newest live segment is the newest generation any record
    has committed, and no later record commits a number at or below it. A
    set past it may be the candidate another device is writing for its next
    commit, or one a prepared Master Key epoch wrote ahead of its activation,
    and stays.
  - Nothing left on Storage after `prune` reaches such a generation: every
    current Container is mapped by a live segment the Snapshot records
    (KL-7), the Journal records that selected the superseded ones are gone,
    and an older Index Snapshot that records one can no longer be replayed to
    the head, so it is not a starting point a recovery could use (CK-9, RV-1);
    an ordinary one goes in the same `prune` (CK-6).
  - A replica of a superseded generation that is missing is not a degraded
    set (KL-5) and is never repaired (KL-13).
  - A device that read an older head a moment ago has already read its key
    table; a generation disposed of under it does not stop the fetch it is
    making, and `trash` keeps the rest recoverable.
  - Replica names carry a generation and not a commitment (KL-14), so every
    set listed under a superseded generation's number goes with it, a
    candidate that lost its commit slot at that number included, which
    KL-12 would otherwise leave to orphan cleanup: no current Container
    depends on it (KL-7), and `trash` keeps it recoverable.
  - A Journal record `prune` left in place still selects the generation it
    committed, so where one is left no generation is disposed of in that run;
    the next `prune` takes both.
- **KL-19.** A device keeps, in its Index, what the committed Keyring maps
  each current Container to — its Key Envelope or its key-lost marker
  (KL-7) — taken from the live segment that maps it, with that segment's
  generation and its `master_key_epoch`. A fetch opens a Container with
  the envelope the device keeps, and reports a Container whose kept entry is
  the key-lost marker as key-lost (KL-17), without reading the Keyring; where
  the device keeps nothing for a current Container from a live segment its
  checkpoint names, the fetch reads the live segments (KL-6, KL-20) and keeps
  what it read. The replicas on Storage stay the copies a restore, a repair
  and a commit rely on (KL-6, KL-11, KL-13): what the device keeps is a cache
  of one committed replica, nothing a restore or repair decides is taken from
  it, and a commit takes from it only the current elements of a live segment
  that lost every replica (KL-16). A segment a commit finds mostly stale by
  counting what it keeps is confirmed against that segment's replica before it
  is rebuilt (FM-17). *(Form: test)*
  - The device keeps a segment's entries only while its checkpoint names
    that segment as live: when it keeps entries, an entry of a Container that
    left the current set goes, so does an entry of a segment no longer live,
    and so does every entry of an earlier epoch at a Master Key rotation
    (KL-10). Entries of a segment the checkpoint no longer names are not used,
    even for a Container whose element a replacement carried over unchanged.
  - A catch-up made on its own, or the one a fetch begins with, that moves
    the catalog reads the live segments that became live while it caught up —
    every one, for a catalog that stood at no committed state — and keeps
    their entries; a read that fails keeps nothing and fails no catch-up, and
    the fetch after it reads the Keyring itself. A commit made on the device
    keeps the entries of the segments it added, and of every live segment it
    read. Its finding, where it
    had to step over a position, is the run's to report as any read's is
    (KL-15). The catch-up a writing run begins with keeps nothing, so where
    that run commits nothing and reads no live segment itself (a freeze that
    does keeps what it read, below), the next fetch reads the Keyring itself.
  - A freeze learns which current Containers carry a key-lost marker from
    the entries the device keeps, without reading the Keyring. Where it keeps
    nothing for a current Container from a live segment its checkpoint names,
    it reads the live segments the check before its scan (KL-11) did not read,
    one valid replica each, and keeps what it read.
  - A run that opens its Containers with entries the device keeps reads no
    replica, so it establishes nothing about the set and reports nothing of
    it; the read that took the entries reported what it found (KL-15).
  - The entries are device state: no Index Snapshot carries them and nothing
    of them reaches Storage (CK-7). An envelope is sealed under a key derived
    from the Master Key (FM-14), so keeping it on the device keeps no key
    material in the clear.
- **KL-20.** The Library's key table is the union of the key tables of its
  live Keyring segments — the generations the committed control state names
  as live (FM-15, FM-16) — restricted to the Containers that are current. The
  live segments together map every current Container exactly once (KL-7). A
  reader refuses a live set in which one current Container is mapped by two
  segments, since that is two answers to which key opens it, and one in which
  a current Container is mapped by none. An element of a Container that is no
  longer current may remain in a segment, which is never rewritten to drop it,
  and is ignored. A Journal record changes the live set by the segments it
  adds and removes (FM-15): every removed segment is live before it, and every
  added one is newer than every segment live before it. A record naming one
  Keyring tuple in place of the segments is a form no reader takes (FM-15); a
  Keyring generation written before segments existed is one live segment
  wherever the live set names it, and is not split. *(Form: test)*
