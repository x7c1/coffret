# Checkpoint and Prune

Rule prefix: `CK`. What an Index Snapshot checkpoint records, which Journal
records become eligible for `prune`, the gate that must pass before they are
deleted, what a Snapshot carries beyond the checkpoint, when and where one is
uploaded, how a device brings a stale Index up to the head, what it holds
while it does, and how more than one process on a device shares one Index.

Concept background: [Index Snapshot](../../concepts/index-snapshot/),
[Journal](../../concepts/journal/), [Index](../../concepts/index/).

## Rules

- **CK-1.** An Index Snapshot records both the control-head generation it
  represents and the last Journal generation it applies; recovery starts from
  the head generation and replays the later Journal successors. *(Form: test)*
  - The last applied Journal generation is never past the head generation. The
    two coincide after an ordinary commit, where the head is the Journal record
    applied to reach it, and diverge only downwards at an epoch activation,
    whose Snapshot takes a head position without being a Journal record (CP-6,
    FM-13). A checkpoint claiming a Journal generation past its head names
    records applied to reach a state the head does not cover, so a reader
    refuses the pair rather than starting from it — in a Snapshot's payload
    (FM-16) and in an Index one was restored into alike (RV-5).
- **CK-2.** An ordinary Index Snapshot preserves the next commit slot from
  the Journal record it reflects; once that record is pruned, the Snapshot
  remains the source of the slot. *(Form: test)*
- **CK-3.** An Index Snapshot belongs to one Master Key epoch and records the
  exact committed Keyring tuples it depends on: `master_key_epoch`, and the
  generation, replica count, and `set_digest` of every live Keyring segment
  its head stands on (KL-3, KL-20), as the manifest's `keyring_segments`
  (FM-16). *(Form: test)*
- **CK-4.** Journal records at or before the Snapshot's last applied Journal
  generation and older than the current head become eligible for `prune`;
  the record that is the current head never does (CK-6). *(Form: test)*
- **CK-5.** `prune` may run only when the Snapshot preserves the exact
  live Keyring segments its head stands on and every live segment's replica
  set is complete (KL-2),
  and every piece the Snapshot's manifest lists is on Storage
  and is the piece the manifest names, and the pieces together make one
  Snapshot (FM-16) — otherwise deleting the records could destroy the only
  evidence or envelopes a recovery still needs, or leave the Library with no
  checkpoint a reader takes (CK-9). *(Form: test)*
  - Whether a piece is on Storage is read from the listing of the pieces' name
    prefix, which lists no Container (FM-12); each piece is then held to what
    a reader adopting the manifest holds it to (CK-9). A refusal names every
    piece missing and every piece that is not the one named, and removes
    nothing.
  - A Snapshot `prune` writes itself (CK-8) has had every missing piece it
    lists written again before its manifest, so a refusal is of a Snapshot of
    the head another device wrote, or of pieces Storage lost or damaged after
    they were written. `prune` does not write them again: the next `prune`
    after a commit writes a Snapshot of the later head and rests on that one
    instead.
- **CK-6.** `prune` deletes only eligible Journal records, the superseded
  Keyring generations KL-18 disposes of after them, the ordinary Index
  Snapshots older than the one it rests on, and the pieces of a generation at
  or below that one's head which it does not list; it never deletes the
  Snapshot it rests on, a piece that Snapshot lists, Containers, or the Entries
  inside them. Its purpose is to bound retained Journal history, the Keyring
  generations and checkpoints kept beside it, and recovery replay.
  *(Form: test)*
  - `prune` is the formal operation name in documentation and code.
  - An older ordinary Snapshot under an `idx-` name goes, whatever its form,
    because the Snapshot `prune` rests on has passed CK-5
    and is newer, so a catch-up takes that one (CK-9) and no reader starts
    from the older one again. An activation Snapshot stands in the head chain
    under a `head-` name and is no Journal record, so it stays (CK-4). The
    older Snapshots and the pieces go whether or not every eligible record
    did.
  - A piece's generation is that of the checkpoint that first wrote it
    (FM-12). So where a piece is of a generation at or below the head and the
    Snapshot `prune` rests on does not list it, no Snapshot left at or below
    the head lists it but an older one `prune` could not trash, which no
    catch-up takes while the newer one stands (CK-9). A piece of a later
    generation stays: a device checkpointing a newer head may have written
    it and be about to create the manifest that lists it (CK-8). A
    device that listed the pieces before `prune` trashed one, and then creates
    a newer manifest naming it, has written a manifest readers step over
    (CK-9); the Snapshot `prune` rested on is still there to start from.
  - Each goes by the recoverable `trash` that removes a Journal record, every
    object listed under a piece's name included (FM-12). One already gone
    when its turn comes is not a failure — another device pruned first — and
    one Storage will not trash is reported and left for the next `prune`.
  - The current head is excluded from eligibility (CK-4) so that every
    device and every implementation can rely on the head record existing.
    CK-2 lets the Snapshot carry the next commit slot, so the Library could
    stand on the Snapshot alone; keeping the head costs one object and
    spares every writer — including one on another device that read the
    head a moment ago and is about to consume its slot — from depending on a
    head chain whose newest link is a Snapshot, which no ordinary commit
    exercises.
  - `prune` runs when it is asked for, and at no other moment: nothing runs
    it after a commit or a checkpoint. Whether and when a device prunes
    without being asked is a policy choice, like CK-8's threshold, and this
    implementation makes none.
  - A device that reads the Journal while another device prunes it can find
    a record gone that its listing named: a catch-up replaying from a
    starting point older than the Snapshot, or a commit reading the records
    committed since its batch was prepared (CP-4). That run fails on the
    missing head and commits nothing; run again, its catch-up starts from the
    Snapshot `prune` rested on (CK-9) and goes through.
- **CK-7.** An Index Snapshot carries the Catalog of the whole Library — every
  current Entry and its Container, including Entries under subtrees the
  uploading device does not map (EP-9), and the Library's name (FM-16) — and
  carries no device state: no local root mappings, local paths, which Entries
  the device has materialized (EP-10), spool locations, or upload progress. Two
  devices that map different parts of one Library restore identical Catalogs
  from the same Snapshot. *(Form: test)*
- **CK-8.** An Index Snapshot is written at three moments, by the device
  performing the operation: when the Journal committed since the newest
  checkpoint has grown past the checkpoint policy's threshold — judged by the
  committing device after its commit, which has just replayed that stretch —
  before `prune` (CK-4, CK-5), and at Master Key epoch activation (MR-2). It
  is not written after every commit: a commit pays for its own batch, never
  for the whole Library's Index. The threshold is a checkpoint-policy
  parameter, not a format constant; it weighs the replay a stale device
  would otherwise perform against the Snapshot upload that replaces it, and
  it is a trigger, not a bound — the record that crosses it, a Snapshot
  upload that fails, or a single oversized record can each leave more than a
  threshold's worth of Journal to replay until the next Snapshot lands. A
  failed Snapshot upload leaves the commit valid — the records it would have
  covered remain replayable — and the next qualifying moment writes one.
  *(Form: test for the moments and the failure behaviour; the threshold's value
  is a design decision recorded outside this register; not yet implemented: the
  Snapshot written at epoch activation. How its pieces are handled is to be
  decided together with CK-6 when it is: an activation Snapshot stays through
  `prune`, but were it written as a manifest, `prune` would trash the pieces it
  lists that the Snapshot `prune` rests on does not, since those are of a
  generation at or below that one's head, and leave it naming pieces that are
  gone)*
  - An ordinary Snapshot is written as a manifest and its pieces (FM-16),
    pieces first. The device cuts afresh only the ranges its Index marks
    changed since the pieces it keeps — those of the latest manifest it wrote
    or adopted (CK-9) — and lists every other kept piece again under its name.
    It writes each piece the manifest is to list that Storage does not hold,
    under its content-derived name (FM-12), by unconditional write: a second
    object under a name that fixes its content is harmless. Only then does it
    create the manifest, by the conditional create of CK-10, which is the
    checkpoint. Once the checkpoint stands, the device keeps as its own the
    pieces of the manifest at the slot — its own, or the same head's found
    there (CK-11) — and it clears its marks, in one Index operation.
    That operation keeps nothing and clears nothing where the Catalog no
    longer stands at that head — another process carried it past — since
    clearing the marks would lose the changes past it. Pieces not kept cost
    only uploads: the checkpoint stands, the marks still say what changed
    since the pieces kept before, and the next checkpoint writes those
    ranges. A device keeping no pieces writes every piece. A failed piece or manifest upload leaves the marks in place,
    so the next qualifying moment writes those ranges. *(Form: test)*
  - Before creating the manifest, the device lists the pieces on Storage by
    their name prefix, and writes again, under the same name, any kept piece
    the manifest is to list that is absent, rebuilt from its unchanged range of
    the Catalog. It never writes under a piece's name content other than that
    piece's: a kept piece whose range the Catalog no longer holds as the piece
    did is cut afresh as a changed range instead. *(Form: test)*
  - A device that has only caught up (CK-9) and finds the Journal since the
    newest checkpoint past the threshold MAY write the current head's
    Snapshot into that head's `snapshot_slot` (CK-10); it is not obliged to.
    Whoever writes it, the result is one checkpoint (CK-11).
- **CK-9.** A device brings a stale Index up to the head from the newer of
  two starting points: its own Index, or the newest valid checkpoint — an
  ordinary Index Snapshot under an `idx-` name, or an activation Index
  Snapshot under a `head-` name, which are equally checkpoint candidates
  (FM-12). When the checkpoint is newer it adopts that Snapshot's
  Library-wide content and keeps its own device state (CK-7); when its own
  Index is newer, as it usually is between Snapshots, it keeps that. Either
  way it then replays only the Journal records committed after its starting
  point. Each record carries what the Containers it added hold (CP-11), so
  replay reads records and opens no Container. The checkpoint policy reduces
  that replay when Snapshots succeed; failed uploads and oversized records can
  leave more than its threshold to replay (CK-8, CK-12). *(Form: test)*
  - A candidate that does not open is not valid, and neither is one whose
    declared length is past the ceiling its kind may be (FM-11): both are
    stepped over, and the walk goes on to the next older candidate rather than
    reporting the one it could not take. A length no writer produces is
    evidence about that one object, as a tag that fails to verify is, and a
    walk that stopped at it would let anybody with write access to Storage
    keep the device from ever catching up with a single object.
    A length this build cannot address is not stepped over: that is this
    device's own limit rather than anything wrong with the object, and it is
    reported. *(Form: test)*
  - A candidate is a manifest (FM-16), and is valid only with its pieces: every piece it lists is
    found, opens under the piece purpose key, has the digest the manifest names
    it by, and holds the range the manifest gives it, and the pieces together
    make one Snapshot (FM-16). A manifest whose pieces fail any of these is
    stepped over as a candidate that does not open is, a piece whose declared
    length is past its kind's ceiling (FM-11) included. The pieces are not
    held under CK-12's budgets, which bound the records the walk keeps.
    *(Form: test)*
  - A device asks Storage for eight of these objects at a time at most: the
    records past the newest ordinary Snapshot, all of which the catch-up wants
    whatever its walk finds, and the pieces of the manifest it reads. Whichever
    arrives first, they are taken in the order they would be read one by one, so
    the outcome does not vary with it. What waits for its turn is held beside
    CK-12's budgets. The number is this build's parameter, not a format constant.
    *(Form: test)*
  - Whoever waits at a catch-up that a join runs is told how many of these
    objects were read out of how many, from where the manifest says how many
    pieces there are. *(Form: test)*
  - A candidate in a form no reader takes — a whole-Library Snapshot (FM-16)
    — is not stepped over: it opens, and is refused as a schema this build
    does not read (FM-16), not taken for a candidate that does not open. The
    catch-up stops there, adopting nothing, and so does one whose replay
    meets a record in a form no reader takes (FM-15), with every record before
    it applied and none of it. Either way the device tells the person the same
    thing: the Library was written before this build's format and is to be
    made again — not that its control state is corrupt, since the object
    arrived whole and is a form no reader takes. *(Form: test)*
  - A device that adopts a manifest keeps its pieces as the ones its next
    checkpoint lists again (CK-8), with no range marked changed.
    *(Form: test)*
    - Adopting is two Index operations: replacing the Catalog's content with
      the Snapshot's, then keeping its pieces. A stop between them leaves the
      pieces kept before, with the ranges the replacement changed marked,
      which still says what the next checkpoint has to write. Where another
      process carries the Catalog past the adopted checkpoint in between, the
      pieces are not kept, for the reason CK-8 gives.
  - A Snapshot is adopted with every live segment its `keyring_segments`
    names (FM-16): the device then stands on those segments (KL-20).
  - Adopting a Snapshot another device wrote is safe for the same reason
    restoring from one is: it is authenticated under a purpose key derived
    from the Master Key (RV-3), and its checkpoint names the committed
    Keyring tuples it depends on (CK-3).
  - An Index records which checkpoint it adopted — the name of the Snapshot
    object its Library-wide content came from (FM-12) — so that a later
    catch-up reads its own starting point off the Index instead of going back
    to Storage for it. An Index that has only ever replayed records has
    adopted none, and a replay leaves the recorded checkpoint where it was: it
    is where this Index started, not where it now stands (CK-1).
  - Each device-side Index operation that writes — replacing the Catalog's
    content with an adopted Snapshot's, keeping a piece list (CK-8), replaying
    a record, applying this device's own committed batch — is
    all-or-nothing. An operation interrupted part-way leaves the Index exactly
    as it was rather than half-applied, so a catch-up that failed is simply run
    again.
- **CK-10.** Each Journal record carries a `snapshot_slot`, reserved by its
  writer before the commit in the same form as a commit slot (CP-2): the one
  place where the ordinary Index Snapshot representing that head is created,
  by conditional create against it (CP-3) — its manifest, after its pieces
  (CK-8, FM-16). The Snapshot carries that head's
  generation and is named `idx-<generation>` for it (CP-15, FM-12, FM-13). An
  activation Snapshot is already the full checkpoint of the head it is, so no
  ordinary Snapshot is written for it. *(Form: test)*
  - The reason is that the second object would be a multi-megabyte duplicate
    of a checkpoint the Library already holds, not that its name would
    collide: an activation Snapshot is named for its place in the head chain
    and an ordinary one for the head it checkpoints, so the two names never
    meet (FM-12).
- **CK-11.** Losing that conditional create is not a failure. The loser
  reads the slot back: a valid Index Snapshot there that represents the same
  head (CK-1, CK-3), a manifest (FM-16), means the checkpoint
  exists and the loser's own upload is done — two Snapshots of one head would
  be the same checkpoint. A manifest is read back alone: whether its pieces
  are all there is what a device adopting it checks (CK-9). Anything
  else at the slot is reported as Storage corruption and is neither
  overwritten nor written under another name, because a second name for one
  head would leave readers two checkpoints to choose between. *(Form: test)*
  - A slot holding nothing is not "anything else": the refusal decided
    nothing (CP-3), so the upload is attempted again rather than reported.
- **CK-12.** A device catching up holds at most 256 decoded control objects,
  and at most 64 MiB of their payloads, out of the walk down the checkpoint
  candidates it makes to find its starting point (CK-9). The walk keeps the
  Journal records it passes because the replay that follows comes back up over
  exactly those generations, so holding one saves fetching it twice; a record
  that would not fit under either budget is passed over, the walk carries on,
  and the replay reads that one from Storage again. The two numbers are this
  device's memory budget, not format constants; they weigh the second fetch a
  passed-over record costs against the memory holding it would take, and they
  are what this build holds at most, not a figure another implementation must
  match — one that holds fewer, or none, and reads every record twice is
  equally correct, because what the rule obliges is that the outcome not vary
  with how much is held. *(Form: test)*
  - Nothing else about the catch-up changes: the same starting point is
    adopted, and the same records are replayed in the same order to the same
    head. A single record too large to be held on its own is one of the ones
    read twice.
  - What the budgets bound is what one device holds in memory at once. They
    are not a bound on how far the walk goes, on how many records a replay
    applies, or on how large one record may be — FM-11 bounds that — and the
    stretch they are walked over has no bound of its own: CK-8's threshold is
    a trigger, so a Snapshot upload that never lands leaves that stretch
    growing until the next one does.
- **CK-13.** One Library's Index may be open in more than one process on a
  device at once — a server answering a browser while the same person runs a
  command at a terminal — and each stays usable while the other reads or
  writes. A read never waits on another process's write: the Index is kept in
  a form under which readers and one writer coexist, which for the prototype's
  catalog file is SQLite's write-ahead log. A write that meets another
  process's write waits for it, for a bounded time of the order of seconds,
  rather than failing at once and reporting the Index unusable, and each
  operation stays all-or-nothing (CK-9) whichever process makes it. The wait
  is this build's parameter, not a format constant: it weighs a listing
  somebody is looking at against one commit of one flow holding the write,
  which is what normally stands on the other side of it. *(Form: test)*
  - The rule lives here rather than under a prefix of its own because this
    mechanism already holds what a device's Index operations owe when they
    write (CK-9), and sharing the Index between processes is one more such
    obligation rather than a mechanism of its own.
