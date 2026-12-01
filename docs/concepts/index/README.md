# Index

## Definition

**Index** is a device's local store of a [Library](../library/)'s cached
[Catalog](../catalog/) and the records of how that device holds and changes the
Library. It lets coffret browse names, locate stored Entries, and compare local
files without asking [Storage](../storage/) for every lookup.

## Mental Model

The Index keeps six kinds of information with different recovery properties:

| Part | What it records | After loss |
| --- | --- | --- |
| Cached Catalog | Current Containers, Entries with their current and captured paths and their entry numbers, and the checkpoint reached | Reconstruct from intact control state |
| Device-local records | Mappings, materializations, pending work, and reservations | Restore the Index from a backup of this device, or re-establish the records on this device |
| Held parcels | Which parcels of which Containers this device keeps the ciphertext of | Nothing to recover: the parcels are read from Storage again when next wanted |
| Folder totals | For each folder of the Library, the Library root among them, what the current Entries at every depth below it come to: how many there are and how many are present, the plaintext bytes of each of the two, and the newest modification time among them; and for the whole Library, how many Containers are current | Nothing to recover: counted afresh from the cached Catalog and the materialization records |
| Kept envelopes | For each current Container, the [Key Envelope](../key-envelope/) or key-lost marker the committed [Keyring](../keyring/) maps it to, with the Keyring generation and Master Key epoch it was taken from | Nothing to recover: read from the committed Keyring again by the next catch-up that moves the catalog, or by the next fetch |
| Kept pieces | The pieces of the latest Index Snapshot manifest this device wrote or adopted — for each, the Entry Path its range starts at, its object name and its Entry count — and which of their ranges the cached Catalog has changed in since | Nothing to recover: with no list kept every range counts as changed, so the next checkpoint writes every piece |

A new device restores the Catalog and chooses its own mappings. Rebuilding
only the cache preserves the existing device-local records. Losing the whole
Index loses those local records too; Storage contains no copy of them
(spec: CK-7, EP-9, EP-10, OC-2).

The cached Catalog is as current as the device's last catch-up made it. An
Index, and its cached Catalog, is **stale** when that catch-up finished and the
Library's head has moved past it since, because another device committed.
Nothing on this device knows that until a catch-up, a read Storage refuses, or
a look at the names of the Library's heads shows it. Such a look reads no
object and changes nothing, so a stale Index answers as the Catalog stood when
it was last caught up until a catch-up brings it forward (spec: CK-9, FM-12).

The **folder totals** are a count of the cached Catalog and of this device's
materialization records, kept so that what a folder comes to is read from the
folder's own totals rather than counted out of every Entry below it each time
it is asked. Being a count of the other two parts, they say nothing those do
not: a folder has totals exactly where a current Entry stands under it, as a
folder exists exactly there (spec: EP-2). Beside what a folder comes to, they
keep when the files directly in it were last deposited, which is when the
folder was deposited as a book, so the most recent books are read off the
folders' own totals rather than grouped out of every Entry (spec: LA-41). They
are brought up to date by every write of the Entries or of the materialization
records, in the same transaction as the write, so no read finds them out of
step with what they count; an Index the cached Catalog is restored into counts
them afresh. Like the device-local records they are this device's alone: no
Index Snapshot carries them and nothing of them reaches Storage (spec: LA-45,
CK-7).

The **kept envelopes** are this device's copy of what one committed replica of
the Keyring maps each current Container to: its envelope, or the key-lost
marker where the committed control state has none. They are what a fetch opens
a Container with, so a fetch reads the Keyring from Storage only where the
device keeps nothing for a Container it wants. Each is taken from the live
Keyring segment that maps its Container, and used only while the checkpoint
names that segment as live: a catch-up made on its own, or the one a fetch
begins with, that moves the catalog reads the segments that became live while
it caught up and keeps theirs, a commit made on this device keeps the segments
it added and the ones it read, and a fetch that had to read the Keyring keeps
what it read. The catch-up a sync or another writing run begins with keeps
nothing, so where that run commits nothing the next fetch reads the Keyring.
Entries of a segment no longer live open nothing and go when the next ones are
kept, and a Master Key rotation, which brings a new epoch, replaces them all.
Beside them the device keeps, for each Keyring replica it read and verified,
the digest the provider listed it under, so the check before a commit reads
only the replicas whose listed digest changed. Like the folder totals, the
kept envelopes and these digests are this device's alone, no Index Snapshot
carries them, and nothing of them reaches Storage; an envelope is sealed
under a key derived from the Master Key, so keeping it here keeps nothing in
the clear. The replicas on Storage stay what a restore, a
repair and a commit rely on (spec: KL-19, KL-6, KL-11, KL-13, CK-7, FM-14).

The **kept pieces** are what this device knows of the Index Snapshot it
stands on: the list of pieces of the latest manifest it wrote or adopted, and
a mark on each piece whose range the cached Catalog has changed in since. Every
write of the cached Catalog — a replay, this device's own commit, a restore —
marks, in the same transaction, the range each Entry Path it changed falls in,
so a checkpoint cuts afresh only the marked ranges and lists every other piece
again as it is; keeping a new list clears the marks. A device that adopts a
manifest keeps its pieces with no range marked; one that adopts a whole
Snapshot keeps none, which counts every range as changed (spec: CK-9).
Where a piece ends is
this device's writer parameter and no part of the format. Like the kept
envelopes they are this device's alone, and no Index Snapshot carries them as
such (spec: FM-16, CK-7).

A **held parcel** is a parcel of a Container's chunk sequence this device read
and keeps on its own disk, beside the spool, so that reading a page a second
time asks Storage for nothing. It is ciphertext kept for reading again rather
than a record of anything: losing every held parcel costs only reads the
provider can observe, never correctness. The Index records which parcels are
held, and it is still what names the files: a fetch finds a parcel by its row,
never by looking in the directory. A parcel is let go once every Entry it
covers that this device maps is present or witnessed absent, or by the
device's next fetch, catch-up, or deletion after its Container has left the
current set (spec: PK-19, PK-21). When a server opens the Library, before it
serves anything, any parcel file in the directory that no row names is
discarded; that sweep only removes what the Index does not name, and never adds
a row. A parcel the record says is held whose file is gone, or no longer
authenticates as that parcel, is **unheld**: it was not held after all. The
device reads the parcel whole from Storage again and says so, rather than in
silence, because that second read is one the provider observes (spec: PK-20,
PK-21). A parcel that did not arrive whole is not held either, and is asked for
again whole (spec: PK-21).

For a current Entry, **present** means this device recorded materializing it
at its current path and has not witnessed its file go. **Remote** means every
other current Entry: never materialized here, or recorded absent. An Entry a
rename gave a new path is therefore remote until its file is relocated there:
the record at the old path still says its file is present, but that does not
make the Entry present (spec: EP-10). These states describe local
availability; key-lost describes whether the Container can be decrypted, and
locked describes whether the running Library holds its Master Key.

A materialization record names the Entry its file is a copy of by that
Entry's Container and entry number, never by the path the file stands at. The
Index keeps the name current as a replacement — an update, a freeze absorbing
the file, a rebuilt Pack — gives the Entry a new Container and number: a
record whose Entry a record replaces at the path the Entry stood at follows
the replacement, and one whose Entry an adopted Snapshot no longer holds
follows the Entry standing where its own stood, where that Entry's Container
is new to the device. An Entry that was current already is never taken for
the record's own, however it came to the record's path (spec: EP-10).

It also carries the content hash of the Entry the file was made to match, and
it can outlive that Entry. Once the Entry leaves the
Library, a record still saying present marks the file as departed, and the
hash it carries is what tells an unedited file from an edited one, since the
Entry's own hash leaves the cached Catalog with it. The device forgets the
record once the file has gone to the desktop's trash or from the disk; a
forgotten record is not an absent one, because it witnesses no deletion
(spec: EP-15).

The Index keeps each Entry's entry number beside its paths, which is how it
finds the Entry a replayed rename names (spec: FM-9, FM-15). A rename changes
an Entry's current path and leaves this device's file where it was placed, so
the materialization record stays with the file and records the Entry's new
path until the file is relocated to follow it. While it waits, the file is not
the Entry at its own path: a scan neither reports it as deleted or departed nor
carries it in as a new file (spec: FM-15, EP-10). A device that adopts a
Snapshot past the rename records the new path the same way. A sync or a fetch
relocates the file before it scans or places anything, and only once the file
is relocated does the record follow it to the new path; a relocation that is
refused or interrupted leaves the record where its file is, and the next run
finishes it (spec: EP-10). Once the Entry leaves the Library the wait ends,
and the file is judged where it stands like any other: departed where no
current Entry stands there (spec: EP-15). Wherever another Entry stands at the
path a record's file stands at, by a rename or an addition, the device forgets
the record instead, since the file is not a copy of that Entry
(spec: EP-10, EP-11).

A **spool** holds a new Container's ciphertext on this device. A **pending row**
is its local provenance: which batch created it, where its spool and uploaded
object are, whether spooling finished, and whether a commit may have been
attempted and, for its batch, at which commit slots. Settlement uses that
evidence to distinguish work it can reclaim, work whose interrupted refresh it
can complete, and work it must retain.

A row records its uploaded object only once the upload has answered, so a row
whose spool finished and that names no object is not proof that nothing of its
Container is on Storage: the run may have ended between the upload and the
record. Settlement therefore looks the Container up by the name its ID gives it
before it disposes of such a row (spec: OC-2).

| Settlement evidence | Action |
| --- | --- |
| An abandoned batch proven never attempted, or an attempted one whose every recorded commit slot holds another record | Dispose of its spool and of its Container on Storage — the object the row names, or the one found under the Container's name — then remove the row |
| A completed spool whose Container is current, or named by the record at a slot its batch attempted | Complete this device's materialization records |
| An attempted or unknown commit, without proof of abandonment | Retain the ciphertext and provenance |

Only a run with exclusive ownership of this device's pending work may settle
it, so another live producer's files cannot be reclaimed (spec: OC-2, OC-3,
OC-7). A sync settles before it scans, and so does a freeze before it builds
its own Packs (spec: OC-9). Completion needs nothing but a caught-up Index, so
it also follows every other catch-up that is free to take that ownership — a
server's as it starts, a fetch's — while reclaiming and retaining stay with
settlement (spec: OC-7).

A **reservation** records a drop's choice to add its files as a
[Pack](../pack/): the folder the drop was made onto and each Entry Path it
writes, recorded before that file lands. Like a pending row, it outlives the
process that wrote it, which is its purpose: a sync leaves a reserved file
alone and says it waits for its Pack, and a server started afterwards takes
every reservation up in the order they were made. The freeze that packs any of
its files releases it with its commit; one that finds none of them eligible any
more releases it and says why (spec: PK-17, LA-12).
Precise spool transitions and cleanup conditions belong to the
[specification register](../../spec/orphan-cleanup/).

## Examples

- The Index lists every page under `books/` on a laptop that maps only
  `albums/`; opening a remote page is the step that reaches Storage.
- Rebuilding an older cache leaves the device's mappings and pending rows
  intact. A lost Index file requires those local records to be recovered
  separately.

## Collocations

- reserve (a drop's files for a Pack, by recording a reservation before the
  first of them lands)
- take up (every reservation, as a freeze over its paths, once a server has
  caught up or the Library is unlocked)
- release (a reservation, with the commit that packs any of its paths, once
  a freeze finds none of them eligible, or with the undo of an add a person
  stopped (spec: LA-36)) — never *delete*, which is the Library's verb for
  Entries
- rebuild (the cached Catalog in an Index from Storage)
- refresh (the Index after a commit, including this device's local records)
- catch up (a stale Index to the available committed head)
- restore (the cached Catalog from an Index Snapshot)
- adopt (a checkpoint into an Index)
- announce (a spool by recording its pending row)
- mark (a recorded spool complete, a materialized file present or absent, a
  materialized file to follow a rename of its Entry, or a range of the kept
  pieces changed, in the transaction of the catalog write that changes it)
- carry over (a materialization record to the Entry that replaces its own)
- re-key (a materialization record to the path its file was relocated to,
  after the file is relocated, or to the path a person renamed its file to on
  disk, once a sync has carried that rename into the Library)
- forget (a materialization record whose Entry left the Library, once its file
  has gone to the desktop's trash or from the disk, or at once where another
  Entry holds the path its file stands at)
- complete (an interrupted commit's local records from its pending row, during
  a sync's settlement or right after any other catch-up that finds its
  Container current; or this device's own commit, whose record another
  process over the same Index applied before the commit's refresh)
- keep (the envelopes of the committed Keyring generation the checkpoint
  names, replacing every envelope kept before; or the pieces of the manifest
  of the checkpoint the cached Catalog stands at, replacing the list kept
  before and clearing its marks)
- hold (a parcel this device read, by recording it beside its ciphertext)
- let go (of a held parcel whose mapped Entries are all present or witnessed
  absent, or whose Container left the current set)
- shed (what this device kept of a parcel that was not held after all, or
  that did not arrive whole: its file, then its row (spec: PK-21)) — never
  *let go*, which is for a held parcel
- discard (a parcel file no row names, as a server opens the Library, before it
  serves anything)
- dispose (of a proven abandoned spool and uploaded object)
- remove (a pending row, once its spool is discarded and nothing of its
  Container can be on Storage — completed, or disposed of with its object
  trashed or shown absent) — never *delete*, which is the Library's verb for
  Entries
- retain (pending work whose commit outcome is unknown)

## Domain Rules

- The cached Catalog is reconstructible from intact control state, while
  device-local records are unique to this device; rebuilding the former must
  preserve the latter (spec: RV-5, CK-7).
- Every Index caches the whole Catalog, so a device can browse Entries it has
  never materialized, including when Storage is unreachable (spec: CK-7).
- Catch-up starts from the newer of the device's cached state and a valid
  checkpoint, then replays later Journal records without opening Containers
  (spec: CK-9, CP-11).
  - The Index refuses a record at or below the head it stands at, changing
    nothing, and catch-up steps over that refusal. Two processes catching up
    one Index therefore converge on the head instead of one of them carrying
    the catalog back (spec: CK-9, CK-13, RV-5).
    - A commit's own refresh meeting that refusal is not a failure: another
      process replayed the record first, and the record at that head is this
      commit's. The refresh then records this device's local records alone —
      the files it placed, the spools that stop being pending, the
      reservations the commit releases — in one operation, and the commit
      completes (spec: CK-9, EP-10, OC-2, PK-17).
- A read from a stale Index answers what the Index lists, which may be an
  Entry's earlier version, while the Container holding it stays within reach:
  readable while it is an untrashed removal, and after trash through a handle
  this device already holds. A removal takes a Container out of the current
  set while its object stays on Storage, so a reader keeps an answer while
  another device commits (spec: OC-6, CP-1).
  - Staleness surfaces as a refusal only once the object is out of reach:
    trashed with no handle here naming it, or gone for good. The reader who
    catches up — a server when the explorer asks, or the one catch-up a
    served Entry fetch makes on such a refusal — sees the current version
    (spec: CK-9, EP-5).
- Concurrent readers and writers may share an Index; producers and settlement
  additionally coordinate ownership of pending work to preserve its provenance
  (spec: CK-13, OC-2).
- A failed trash retains the pending row needed to retry that cleanup, because
  removing the evidence would turn a proven abandonment into an unresolved
  suspected orphan (spec: OC-2, OC-3).
- Local materialization records let a scan distinguish a file that disappeared
  from one this device never held, preventing a partial local Library from
  deleting remote contents (spec: EP-10).

## Related Concepts

- [Catalog](../catalog/) — the shared state cached here
- [Index Snapshot](../index-snapshot/) — the checkpointed Catalog, without local records
- [Mapping](../mapping/) — how local folders represent the Library
- [Library](../library/) — the scope of one Index
