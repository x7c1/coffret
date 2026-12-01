# Storage Object Format

Rule prefix: `FM`. The byte-level form of every Storage Object: the
Container v1 header and its chunked AEAD framing, the encrypted meta
section, size padding, the common control-object framing and the payload
schemas the control kinds carry inside it, the Key Envelope form, and the
names objects carry on Storage — including the name of the one folder a
Library's objects live in.

Concept background: [Storage Object](../../concepts/storage-object/),
[Container](../../concepts/container/),
[Entry](../../concepts/container/entry/),
[Key Envelope](../../concepts/key-envelope/),
[Journal](../../concepts/journal/),
[Index Snapshot](../../concepts/index-snapshot/).

Every key named here is produced under the
[Key Derivation](../key-derivation/) rules. Multi-byte integers are
big-endian throughout.

Every CBOR map an object stores carries each field as a map key equal to its
field number: a small integer that the machine-readable field-number registry
[`field-numbers.json`](field-numbers.json) assigns per map kind. The registry
is normative; the rules below name fields by name, the way readers, errors and
logs do, and FM-9 says how the two meet.

The planned [derived-origin transition](derived-origin-transition.md) replaces
source Container identity with source content identity. It is not part of the
current schema described below; readers and writers still use FM-9's existing
fields until a coordinated implementation changes the format.

## Rules

- **FM-1.** Every AEAD operation in format v1 — the Container meta section
  and chunks, control-object payloads, and Key Envelopes — is
  XChaCha20-Poly1305 with a 256-bit key and a 24-byte nonce. A message that
  fails authentication is rejected whole, and no plaintext from an
  unauthenticated message is released downstream. *(Form: test)*
- **FM-2.** A Container is one object laid out as:

  ```
  offset  size  field
  ------  ----  -----
  0       5     magic = "CFRT1"
  5       1     format version = 0x01
  6       2     reserved = 0x0000
  8       16    Container ID
  24      4     chunk size (plaintext bytes per chunk)
  28      4     meta section length M (padded ciphertext bytes)
  32      M     meta section (encrypted, FM-9)
  32+M    ...   chunk sequence (encrypted, FM-5)
  ```

  An object with an unknown magic or format version is rejected without
  attempting decryption; reserved bytes must be zero. The meta section length
  is the length of the padded meta section exactly as it appears in the object,
  tag included, so it reveals no more about the entry table than FM-9's padding
  leaves visible. The header carries no key material — Key Envelopes live in
  the Keyring only (CP-11) — which is what lets Master Key rotation leave
  Containers byte-for-byte unchanged (MR-1). *(Form: test)*
  - The meta section length has a ceiling of 64 MiB, and a header declaring
    more is refused as the header is parsed. Those four bytes are
    unauthenticated plaintext, read before a key is used at all, and what a
    reader does next is sized by them: the buffer the section is collected
    into, and — for a reader working in ranges — the extent it asks for next.
    Authentication establishes what the bytes are; it never bounds what
    obtaining them costs, so a declaration past the ceiling is refused for the
    price of the four bytes it took to read, on the same terms as an unknown
    magic, rather than after an allocation the tag would then have failed.
  - The ceiling binds a writer too: a Container whose entry table would need a
    longer meta section is refused while it is being laid out rather than
    stored unreadable, so every Container a conforming writer produces is one
    a conforming reader takes. Raising it is a decision a format version makes
    along with the rest of its rule, and never a per-reader one — a decoder
    that let the declared length stand accepts objects every conforming reader
    refuses.
- **FM-3.** The Container ID is 128 bits drawn from a CSPRNG, and the
  Container's object name is the ID as 32 lowercase hex characters
  followed by `.cfrt`. The name therefore says nothing about the content.
  *(Form: test for the name's derivation from the ID; prose for the
  independence claim — the ID generator takes no content input, honored by
  construction and review)*
- **FM-4.** The plaintext stream of a Container is the concatenation of
  every Entry's plaintext in entry-table order (FM-9), followed by zero
  padding up to the next Padmé bucket boundary; the meta section's
  `pad_len` records exactly that padding length. *(Form: test)*
  - Padmé (from the PURBs work) rounds an unpadded length L up to the next
    multiple of 2^(E−S), where E = ⌊log₂ L⌋ and S = ⌊log₂ E⌋ + 1; a stream
    short enough that E − S ≤ 0 is stored unpadded. Overhead is bounded at
    about 12% and is typically a few percent.
  - The padding is all zero bytes, and a decoder verifies it: any non-zero
    byte in the padding tail fails decode.
  - Padding blunts fingerprinting of known content by exact size; what the
    provider still observes is listed under
    [Storage Object](../../concepts/storage-object/), and how padding
    interacts with the Pack size target is governed by PK-6.
- **FM-5.** The padded plaintext stream is cut into consecutive chunks of
  exactly the header's chunk size, the final chunk keeping the remainder,
  and each chunk is encrypted separately with the Container Key as
  ciphertext ‖ tag(16). Decryption authenticates each chunk before
  releasing its plaintext, so a reader never needs the whole Container in
  memory and never passes on unauthenticated bytes (FM-1). *(Form: test)*
  - The writing side is independent of memory for the same reason: the cut is
    fixed by the header's chunk size alone (FM-6), so a writer emits each chunk
    as the plaintext stream passes it and never needs the whole Container in
    memory either.
  - Consecutive chunks covering one plaintext extent form a **chunk run**. Its
    ciphertext extent follows from the header and the meta section alone — the
    chunk size and the meta section length place every chunk (FM-2), and the
    entry table gives the extent to round out to chunk boundaries (FM-9) — so a
    reader can name the bytes covering one Entry, and so the parcels it
    overlaps, before any of them arrive (PK-16, PK-19).
  - An empty padded stream — every Entry empty and no padding added (FM-4)
    — is encoded as exactly one empty final chunk: a message of tag alone.
    The chunk sequence is never empty, so every object still ends with the
    final-chunk domain marking the end of the stream (FM-7).
- **FM-6.** The chunk size is a per-Container format parameter recorded in
  the header, not a format constant; new Containers may adopt a different
  size without a format version change, and a reader honors the recorded
  value. The initial value is 1 MiB. *(Form: test for the parameter
  mechanism; the value choice itself is a design decision recorded outside
  this register)*
- **FM-7.** The nonce of every Container AEAD message is deterministic:
  domain(1) ‖ counter(8, big-endian) ‖ zero(15), with domain 0x01 for the
  meta section (counter 0), 0x02 for a non-final chunk, and 0x03 for the
  final chunk (counter = chunk index, counted from 0 across all chunks).
  One Container Key encrypts exactly one Container (KD-2), so these nonces
  never repeat under a key; the counter and the final-chunk domain make
  reordering, truncation, and extension of the chunk sequence fail
  authentication. *(Form: test)*
- **FM-8.** The associated data of the meta section and of every chunk is
  the full 32-byte Container header, so altering the format version,
  Container ID, chunk size, or meta section length fails decryption.
  *(Form: test)*
- **FM-9.** The meta section is one CBOR map encrypted as a single AEAD
  message under the Container Key. Container-level fields: `schema` (= 1);
  `kind` — `one-file` or `pack`, carrying the explicit kind PK-15 defines;
  `pad_len` (FM-4); and `entries`, the entry table. Each entry records its
  `captured_path` (an Entry Path, EP-1), `offset` and `size` in the plaintext
  stream, `captured_mtime`, and `hash` — the BLAKE3-256 of the Entry's
  plaintext, used for end-to-end verification after decryption and for change
  detection — plus optional `captured_btime`, optional `derived_from` (the
  parent's Container ID and Entry Path, for derived data such as thumbnails),
  and optional `mime`. *(Form: test)*
  - Every field of the meta section's maps — the map itself, each entry map,
    and each `derived_from` — is carried as a CBOR map key equal to the field
    number the field-number registry,
    [`field-numbers.json`](field-numbers.json), assigns it within that map
    kind. A text map key is no field's spelling: a reader looks a field up by
    its field number alone, so a map that carries a required field only under
    a text key lacks that field and is rejected. Field numbers are per map
    kind, so one field number names different fields in different maps. A
    registry row, once published, keeps its map, name and field number for
    good: a field that stops being written is marked retired rather than
    removed, and its field number is never read, written or given to another
    field again. The same holds for every control payload (FM-15, FM-16,
    FM-17), whose maps the registry covers too.
  - The `captured_` prefix states what those three values are: the Entry Path
    and the times **as captured when this Container was written** — not the
    first name the Entry ever had, and not what the Library holds now. A
    Container is one immutable object — rewriting its meta section would mean
    re-encrypting and re-uploading it — so nothing ever updates them. Any
    write of a new Container records the values current at that write: a
    content update writes one under the name the Entry then has, and a
    rewrite of a Pack (a repack, a compaction, the rebuild a delete makes)
    records the names current when it is rewritten, so successive Containers
    for one Entry may each carry a different `captured_path`. The current
    state is the Journal's and its checkpoint's (CP-11, CK-1), which is why a
    record and a Snapshot spell the same values without the prefix (FM-15,
    FM-16) — and why they also carry this `captured_path` beside the current
    one wherever the two differ, so that a device can name both without
    opening the Container.
  - `derived_from` is itself a CBOR map with two fields: `container_id`,
    the parent Entry's Container ID as a 16-byte byte string, and
    `captured_path`, the parent's Entry Path (EP-1) as a text string. The
    prefix is the entry map's own, for the same reason: the reference names an
    Entry as it stood when this object was written, and no rename reaches in
    there.
  - The meta section's plaintext is that CBOR map followed by zero padding up
    to the next Padmé bucket boundary (FM-4), so the meta section length in the
    header (FM-2) is not a proxy for the Entry count or the total Entry Path
    length while the content stream beside it is size-blurred. CBOR is
    self-delimiting, so no length field is added: a decoder reads one CBOR
    item, and rejects the object unless every remaining plaintext byte is zero
    and the plaintext is exactly the Padmé bucket of the map's own length —
    the same two conditions FM-11 puts on a control payload. Without the
    length condition an unpadded map would pass, and its length would leak
    what the padding is there to blur.
  - The maps are forward-open: a reader ignores fields it does not know —
    any field number the registry does not give that map, or gives only as
    retired — and adding a field only adds a registry row and increments
    `schema`. A reader accepts any `schema` of 1 or above and rejects anything
    lower.
  - Ignoring a field is safe only where the field adds something a reader
    may go without. A field that changes what the rest of the object means —
    one a reader that ignored it would apply wrongly, holding state every
    newer reader disagrees with and saying nothing — is **must-understand**,
    and the object that carries one says so in a field of its own: the
    lowest `schema` a reader has to implement to apply it faithfully. A
    reader implementing a lower schema than that refuses the object as a
    typed error saying a newer build is needed, and stops wherever it was
    reading — it never skips the object and never applies part of it. A
    writer sets that field on an object that carries a must-understand field,
    or wherever the map's own rule says every object carries it (FM-15), and
    omits it otherwise; absent, it stands for the lowest schema readers
    accepted when the field was introduced, which a map's own rule names
    (FM-15). A future field of this kind reuses the same field rather
    than inventing another. FM-15 is the first map to carry one.
  - `captured_mtime` is a signed count of whole seconds from the Unix epoch;
    sub-second precision is not recorded, and negative values (before
    1970) are legal.
  - `captured_btime` is when the file came into being, in the same form and
    with the same range as `captured_mtime`. It is optional because not every
    platform and filesystem keeps a creation time: a writer records it where
    the local file reports one and omits the field entirely where it does not.
    Absent means "no birth time was ever captured" and never "created at the
    epoch", so a reader that filled it in would invent a fact about the file.
    Nothing recovers the value later — unlike a name, a birth time is gone with
    the original file — which is why it is captured at Container creation and
    why no rule stamps it onto a file a fetch places (EP-11). For the same
    reason a file the device wrote from bytes handed to it without a birth
    time — a file dropped onto the explorer in a browser (EP-11) — is recorded
    with none: the birth time its filesystem reports is when the device wrote
    it, which is a fact about the copy and not about the file. A file the
    desktop app imports by path is not one of those: the device
    read the person's own file, so it records the birth time that file's
    filesystem reported, where it reported one, rather than the copy's.
  - `mime` is a guess made when the Container was written — a hint, and never
    a verdict. The format guarantees only that the field, where present, is
    what the writer guessed; no reader treats it as authoritative. So an Entry
    carrying no `mime` is not thereby unopenable, and one carrying a media type
    has not thereby been vouched for. What an app serving a Library opens an
    Entry as, and serves it as, is that app's own decision and is made without
    this field; this register holds no rule for it, because nothing the format
    or the Library promises depends on which formats one app can show.
  - An entry's `offset` and `size` are the extent it occupies in the plaintext
    stream, and its end — `offset + size` — is below 2^63, the bound FM-19
    puts on every integer this format carries, so every entry has an end that
    is a position in the stream. The positions below that bound are the
    plaintext stream's **address space**, and every extent lies inside it. A
    writer laying a Container out already refuses a table that would need
    more, so no conforming writer produces such an entry; a reader rejects one
    wherever the same entry map is carried — a meta section, a Journal
    record's additions (FM-15), or an Index Snapshot's entries (FM-16) — the
    same way it rejects a table that does not tile.
  - The entry table tiles the plaintext stream exactly: entries are
    contiguous from offset 0, without gaps or overlaps, and their sizes
    sum to the stream's unpadded length. A decoder rejects a table that
    does not.
  - The entry table is an ordered array, and a Container is never rewritten,
    so its order never changes once written. An Entry's **entry number** is
    its 0-based position in that array: an unsigned integer below 2^32,
    scoped to one Container, and assigned without gaps in the order the table
    was written — a Pack's in its freeze's Entry Path order (PK-3), a
    one-file Container's always 0. `(Container ID, entry number)` names
    exactly one Entry, whatever path the catalog currently gives it, which is
    what lets the catalog refer to an Entry without depending on its name
    (FM-15, FM-16). The number is no field of the meta section: it is the
    position itself. A reader refuses a reference to an entry number outside
    the table it names.
  - `offset` and `size` place an Entry against chunk boundaries, which is
    what lets a client tell which parcels of a Pack one Entry overlaps and
    read just those (PK-16, PK-19).
- **FM-10.** The entry table of every Container — one-file or Pack — lists
  at least one Entry. A Container exists only to hold user data: no
  operation writes an empty Container, and control state never travels in
  one (Journal records, Keyrings, and Index Snapshots — ordinary and
  activation, and their pieces — are control objects, FM-11). This holds for every Container,
  not only for Packs (PK-3's no-empty-Pack clause). *(Form: test)*
- **FM-11.** A control object is one object laid out as:

  ```
  offset  size  field
  ------  ----  -----
  0       5     magic = "CFCTL"
  5       1     format version = 0x01
  6       1     kind (0x01 Journal / 0x02 Keyring / 0x03 Index Snapshot
                      / 0x04 activation Index Snapshot
                      / 0x05 Index Snapshot piece)
  7       1     reserved = 0x00
  8       8     generation
  16      2     replica position (0-based)
  18      2     replica count
  20      24    nonce (random)
  44      ...   CBOR payload ciphertext ‖ tag(16)
  ```

  The payload is encrypted with the purpose key of the header's kind
  (KD-4) and the header's random nonce; the associated data is the full
  44-byte header. A future control-object kind is assigned a new kind byte
  and its own purpose key. *(Form: test)*
  - The payload plaintext is the CBOR map followed by zero padding up to the
    next Padmé bucket boundary (FM-4). A control object is one AEAD message,
    so its stored length is its payload's length: unpadded, the length of a
    Journal record, a Keyring, or an Index Snapshot would count out for the
    provider the Entries or Containers it lists, which is what the same
    padding keeps the meta section beside it from doing (FM-9). CBOR is
    self-delimiting, so no length field is added: a decoder reads one CBOR
    item, and rejects the object unless every remaining plaintext byte is zero
    and the plaintext is exactly the length this rule gives that item.
  - An activation Index Snapshot (0x04) carries the same checkpoint content
    as an ordinary one (CK-1, CK-2, CK-3) and, beyond it, the fields activation
    needs. It is a kind of its own — with the info string of its own that
    every kind has (KD-4) — so that an ordinary Snapshot presented as a head,
    or a head presented as an ordinary checkpoint, is refused by FM-12's
    admission table and by the key, before any payload is read, and so that
    recovery and old-epoch cleanup (MR-3) can classify an object from its
    plaintext header without opening it.
  - An Index Snapshot piece (0x05) is one piece of an Index Snapshot: a
    contiguous range of its Entries (FM-16). It is a kind of its own, with the
    info string of its own every kind has (KD-4), so that a piece presented as
    a checkpoint, or a checkpoint as a piece, is refused by FM-12's admission
    table and by the key before any payload is read, and so that old-epoch
    cleanup classifies a piece from its plaintext header alone (FM-13, MR-3).
  - How long a control object may be is bounded by its kind: a Journal record
    256 MiB, an Index Snapshot 512 MiB — ordinary or activation — a Keyring
    64 MiB, and an Index Snapshot piece 16 MiB. A control object is one AEAD message, so there is no
    opening part of one to read first: how many bytes taking it in costs is
    decided by a length nothing has authenticated — the one Storage reports
    for the object, or the one of whatever actually arrives — and a reader
    that believed either would spend a device's memory before the tag it would
    have failed was ever checked. So the declared length is held against its
    kind's ceiling first, and a reader that has only the name holds it against
    the largest ceiling that name admits (FM-12), the kind being inside the
    answer it is deciding whether to take. A writer holds itself to the same
    ceilings, so an object a conforming writer produces is one a conforming
    reader takes.
  - Each ceiling is derived from what its kind's schema costs for a Library
    far larger than any this format has met (FM-15, FM-16, FM-17), with room
    for the schema to grow. None of them is a promise that an object of that
    size is workable: they are the point past which a declared length is not a
    Library at all, and is refused before anything is spent on it. Raising one
    is a decision its payload schema's own rule makes. A Library whose whole
    checkpoint would not fit is checkpointed in pieces (FM-16), which is why
    the Snapshot kinds' ceiling is not raised.
  - An Index Snapshot manifest (FM-16) is held to 16 MiB: a writer refuses
    one past it, so every manifest it writes is one the Snapshot kinds will
    take. The kinds' own ceiling stays the whole form's 512 MiB while a reader
    still takes the whole form, because the kind byte does not say which of
    the two forms an object of those kinds is, and a reader holds a declared
    length to the larger of the ceilings the kind leads to. A piece's 16 MiB is
    some seventy times what a writer cuts a piece at (FM-16), and leaves room
    for a range whose Containers are many.
- **FM-12.** Control objects carry recognizable object names, because
  recovery discovers them by name before any index exists (RV-1, RV-2, RV-3). A
  name states the object's **role** — its place in the Library's control
  state — and its kind rides in the authenticated header (FM-11):

  | name | role | kinds it admits |
  | --- | --- | --- |
  | `head-<generation>.cfrt` | a link in the control-head chain | Journal, activation Index Snapshot |
  | `idx-<generation>.cfrt` | the ordinary checkpoint of one head (CK-10) | Index Snapshot |
  | `key-<generation>-<set_digest>-r<position>-of-<count>.cfrt` | one Keyring replica (KL-14) | Keyring |
  | `piece-<generation>-<digest>.cfrt` | one piece of an Index Snapshot (FM-16) | Index Snapshot piece |

  An object whose header declares a kind the name it is presented under does
  not admit is rejected before decryption, as is one whose generation or
  replica position disagrees with that name. Heads, Index Snapshots, and
  pieces use replica position 0, count 1. *(Form: test)*
  - The head chain is named without regard to kind because both its kinds
    compete for one position: a head's successor is created by conditional
    create against a single slot (CP-2, CP-3), and naming the two kinds
    differently would leave two names — and, on a Storage that keys objects
    by name, two slots — where the commit protocol needs one.
  - `<generation>`, `<position>`, and `<count>` are spelled in decimal with no
    sign and no leading zeros, so one object has exactly one name: a reader
    that accepted `head-007.cfrt` as generation 7 would let two names claim
    the same object.
  - `<set_digest>` is a non-empty string of lowercase hex digits. What the
    digest is computed over is the Keyring's business (FM-17, KL-1); the name
    only needs a single spelling per digest and a token that cannot swallow
    the `-` separators the rest of the name is parsed on.
  - A piece's `<generation>` is the generation of the checkpoint that first
    wrote it (FM-13), and its `<digest>` the keyed digest of its content
    (FM-16), spelled as exactly 64 lowercase hex digits. One name therefore
    stands for one content, and a listing says which pieces exist without
    opening any. A
    name shaped like a piece's whose digest is not 64 lowercase hex digits is
    refused for its digest, as a replica's name is for its `<set_digest>`.
  - A `head-*` or `idx-*` name stands for one object. On a Storage that
    mints identifiers names are not unique, so two control objects can be
    listed under one such name, and that happens only where an exclusion did
    not hold: two successors of one head (CP-3), or two checkpoints of one
    (CK-11). A reader that lists two refuses the Library, naming the object,
    and does not pick one of them: neither is the Library's more than the
    other, and whichever was read, the other would stay invisible to every
    reader that discovers by name. Nothing is read from, committed to, or
    synced with such a Library. A Keyring replica listed twice is not that:
    its name fixes the one content it may hold, so either copy that reads
    back valid is the replica (KL-14). A piece listed twice under one name is
    not that either, for the same reason: its name fixes its content, so
    either copy that reads back valid — that opens, and whose content has the
    digest the name carries — is the piece.
  - Discovery follows the roles: recovery lists `head-*` for the newest head
    and `idx-*` for the newest ordinary checkpoint. A `head-`-named object
    whose header says activation Index Snapshot is a checkpoint candidate
    alongside the `idx-*` objects (CK-9, RV-1); one whose header says Journal
    record is not. That holds whichever form the Snapshot is in: a manifest
    under `head-` is a candidate as a whole Snapshot is (FM-16). A piece is
    not discovered by listing but read by the name a manifest gives it; the
    listing of the pieces' own prefix is what a checkpoint writer (CK-8) and
    `prune` (CK-5, CK-6) read to know which pieces exist.
- **FM-13.** Every control-object payload carries `master_key_epoch`, the
  number of the Master Key epoch that encrypted it: 1 for the Library's
  first epoch, incremented by 1 at each rotation. The epoch is distinct
  from the header's `generation`, which places the object in the Library's
  control history and never restarts at a rotation — so an object name
  (FM-12) is never reused across epochs (CP-13, KL-10). The registry gives
  `master_key_epoch` the same field number in every payload map kind, so a
  reader finds the epoch before it knows which kind's map it holds.
  *(Form: test; not yet implemented: the rotation that writes the new epoch's
  pieces)*
  - Journal records and activation Index Snapshots form one control-head
    chain: the Library's first head is written as generation 0 when the
    Library is created (CP-2), and every successor — whichever kind wins the
    head's commit slot (CP-2) — carries the head's generation plus 1, so chain
    generations are unique across both kinds (CP-6, MR-2).
    - `head-0` is a Journal record with no additions and no removals. A
      Library's first epoch is the one it was created in, so there is no
      earlier epoch for an activation Snapshot to supersede before the first
      commit.
  - An ordinary Index Snapshot carries the generation of the head it
    represents (CK-10), so `idx-<generation>` names that head's checkpoint
    and nothing else.
  - A Keyring's generation is the Keyring's own counter: its first set is
    generation 0, and each later set increments it by 1 (KL-10). A Keyring
    segment is such a set, so each segment has a generation of its own
    (FM-17).
  - An Index Snapshot piece carries, in its header and its name, the
    generation of the checkpoint that first wrote it: the head generation of
    the manifest it was written for (FM-16). A piece is written again only
    under its own name (FM-16), so a later manifest lists it under that same
    generation, and a manifest lists no piece of a generation past its own
    head.
    - A Master Key rotation rewrites every piece under the new epoch's keys,
      for the activation Snapshot that takes the new epoch's first head
      (FM-16, MR-2), so every piece of the new epoch carries that head's
      generation or a later one, and every piece of an earlier epoch an earlier
      one. Old-epoch cleanup (MR-3) therefore tells a piece's epoch from its
      plaintext header alone, as it does for every other control object, by
      holding its generation against the activation's.
- **FM-14.** A Key Envelope is nonce(24) ‖ ciphertext(32) ‖ tag(16) — 72
  bytes: the Container Key encrypted under the container-wrap purpose key
  (KD-4) with a fresh random nonce, with the 16-byte Container ID as
  associated data. An envelope presented for a different Container fails
  to unwrap, so envelopes cannot be swapped between Containers.
  *(Form: test)*
- **FM-15.** A Journal record's payload (kind `0x01`) is a CBOR map with:
  `schema` (= 6); `prev`, the generation of the control head this record
  succeeds, omitted at generation 0 where there is none; `next_commit_slot`
  and `snapshot_slot`, each the Storage's own opaque token for the slot the
  record reserves — the successor's slot (CP-2) and this head's ordinary
  Index Snapshot slot (CK-10) — present as a text string where the Storage
  mints identifiers and absent where the name is the slot (CP-15);
  `keyring_added`, an array of the adoption tuples of the Keyring segments
  this commit adds (FM-17, KL-20), each a map of `generation`,
  `replica_count`, and `set_digest` — the digest as the lowercase hex text a
  replica's name carries it in (FM-12) rather than as the bytes that text
  spells, so one digest has one spelling wherever it travels;
  `keyring_removed`, an array of the generations of the Keyring segments this
  commit removes; `additions`, an array of the Containers the batch added;
  `removals`, an array of 16-byte Container IDs the batch removed (CP-14);
  `renames`, an array of the Entries the batch gave a new current Entry Path,
  absent where it renames nothing; `required_schema`, the lowest schema a
  reader has to implement to apply the record faithfully (FM-9), which every
  record of this schema carries (below); and `library_name`, the name the
  record gives the Library, absent where it gives none (below). Beside the
  Keyring segments, `required_schema`, which says how the rest is to be
  read, and `library_name`, which is the Library's own, those are the record's
  four vocabularies.
  The header carries the record's own generation and the payload carries
  `master_key_epoch` (FM-11, FM-13), so neither is repeated here. Every
  field, at every level, is carried under the field number the registry gives
  it in its map kind, on FM-9's terms. *(Form: test)*
  - `keyring_added` is ordered by generation and `keyring_removed` likewise,
    each strictly, and both are carried, empty where the commit adds or removes
    no segment. A reader verifies both orders and rejects a payload that is not
    in them, for the reason given below for the other arrays.
  - A removed segment is named by its generation alone. A Keyring generation
    names one set for the Library's whole life (KL-10), so it names one live
    segment, and the segment's full tuple is already in the live list it is
    removed from; carrying it again would be a second statement that could
    disagree, as the path a rename leaves would be.
  - What the lists do to the live segments depends on the segments live
    before the record, and is held where the record is applied (KL-20): every
    removed generation names a live segment, and every added segment's
    generation is past the newest live one, since a Keyring's generations are a
    counter every new set takes the next number of (FM-13). A record that
    breaks either is refused there whole. A writer never removes the newest
    live segment in a record that adds none, so no later segment takes the
    number it had (KL-10).
  - A commit adds a segment holding the elements of the Containers it adds —
    several, where they are more than the writer puts in one (FM-17) — and a
    commit that adds no Container adds no segment unless it replaces one that
    lost every replica (below), except the record at generation 0, which adds
    the Library's first segment, mapping nothing (CP-2).
  - One record may add and remove segments in one commit, and that is how a
    segment is replaced. A Container is mapped by one live segment only
    (KL-20), so turning its envelope into a key-lost marker (KL-7) is a commit
    that adds a replacement for the segment holding it — the same elements,
    the marker in place of that envelope — and removes the one replaced. A
    segment that lost every replica is replaced the same way: the commit adds
    a segment with the current elements it can recover and removes the lost
    one. So are the small segments a writer merges and a mostly stale segment
    it rebuilds (FM-17): the commit adds a segment of their current elements
    and removes them. A writer merges and rebuilds only in a commit that adds
    a Container, so a commit that adds none writes no Keyring object beyond
    the replacement of a lost segment and the replicas a repair puts back
    (KL-13). Which such commits a device may make
    while the Keyring is short of a complete set is the commit's gate, not
    this rule's (KL-16).
  - **The whole-Keyring form.** A record of schema 4 or 5 carries, in place of the two
    lists, `keyring_generation`, `keyring_replica_count`, and
    `keyring_set_digest`: the one committed Keyring tuple the commit selects
    (CP-10, KL-3), spelled as a segment's tuple is. A reader takes such a
    record as saying that the live segments are exactly that one (KL-20), so a
    Library written before segments is read without a rewrite of its Keyring.
    A record of schema 6 or above is read by its lists alone, whatever else it
    carries. No commit writes this form any more; a reader takes it, naming 4
    in `required_schema` as below, so that a Library written before segments
    is read.
  - `prev` is the record's own statement of the head it was built on, so a
    replay can confirm that record *g* follows head *g − 1* from the
    authenticated payload rather than from the name the object was fetched
    under. A record above generation 0 carries `prev` equal to its header
    generation minus one; the record at generation 0 succeeded no head and
    carries none. A reader rejects anything else — a `prev` naming another
    head, a missing one above generation 0, and a `prev` on the record at
    generation 0.
  - `additions` and `removals` may both be empty and `renames` absent. The
    record at generation 0 always is such a record: written when the Library
    is created, it commits nothing but the slot it carries (CP-2) and the name
    the Library is created with. A record that gives the Library a name and
    nothing else is such a record too.
  - `library_name` is the **Library name**: what a person calls the Library,
    the same on every device that holds it, as a text string that is not empty
    and holds no control character. A reader refuses a record whose
    `library_name` is anything else. The record at generation 0 carries the
    name the Library is created with, and a later record carries one only where
    it gives the Library a new one; the Library's name is the one carried by the
    latest record that carries one, and a Library none of whose records carries
    one has no name yet. A Library created before records carried a name is
    given one by a record carrying the name and nothing else; two devices doing
    so at once may write two names, and the later record wins, as it does for
    any name. FM-16 carries the name in a checkpoint, so pruning the records
    before it does not lose it. The name is the Library's and no device's: it is
    kept here, under the Master Key; a device's settings hold at most a copy of
    it, which the device writes again from the catalog whenever it creates,
    joins, or unlocks the Library, and which never decides the name. Beside
    that copy, the settings of a Library that has no name yet may keep the
    name of the directory a build before names kept it in, which is what such
    a Library is given by the record above where its records give it none, and
    which the unlock that finds the Library named drops. A device finds a
    Library by name against those copies, and by ID against the ID its
    settings carry. It holds a Library once. A directory holds the Library ID
    its settings carry or, where they cannot be read, the ID it is named
    after; two directories that hold one Library ID — a copy of one, or a
    directory a build before names kept beside the one its ID names — are a
    fault. Until one of them is gone, the device refuses to open the Library
    by its name or by its ID alike, naming both directories and the ID, and
    lists the Library once, marked as needing attention. A Library a device
    knows no name for is said to have none, and named by its ID as its ID —
    never with its ID in the name's place; a command a device suggests for it
    names it with `--library-id`. A Library asked for by its ID and not found
    is said to be one with that ID, never quoted as though the ID were its
    name.
    And no diagnostic event carries the name (EL-1).
  - Each element of `additions` is a map of `id` (the 16-byte Container ID),
    `kind` (`one-file` or `pack`, spelled as FM-9's `kind` spells it, PK-15),
    `ciphertext_hash` (the BLAKE3-256 of the stored object, as a byte string),
    `ciphertext_len`, optional `object_ref` (below), and `entries` — the
    Container's entry table, each element a map of `path`, optional
    `captured_path`, `offset`, `size`, `mtime`, optional `btime`, `hash`,
    optional `mime`, optional `derived_from`, and `deposited_at` (below).
    `captured_path`, `offset`, `size`, `hash`, `mime`, and `derived_from` are
    FM-9's fields verbatim, down to the `captured_path` inside a `derived_from`,
    and carrying the whole table is what lets a device replay a record without
    opening a Container (CP-11).
  - `path`, `mtime`, and `btime` are named without FM-9's `captured_`
    prefix, though an addition takes them from the same entry table: the
    difference is what the map is for. A record is the catalog, and those
    values are what the Library holds from this commit onward, which a later
    record may change. `captured_path` keeps the prefix because it is not the
    catalog's to change: it is the Entry Path the owning Container's meta
    section records, the name it was captured under, so one map can carry both
    names — `path` for where the Entry stands now, `captured_path` for what its
    Container calls it. Keeping one spelling for both would leave a reader
    with no way to say which of the two it had in hand.
  - `captured_path` is present if and only if it differs from `path`: a map
    without it names an Entry whose captured path is its current one, so an
    Entry no rename has given a new path costs nothing for it. One Library
    state therefore has one encoding, as with the orders below, and a reader
    rejects a map whose `captured_path` is present and equal to its `path`
    rather than accepting a second spelling of it.
  - A commit takes each captured path from the entry table of the Container it
    adds, as that Container's meta section records it, and not from the paths
    its batch was asked to commit; a checkpoint copies it from the catalog
    (FM-16).
  - `deposited_at` is the Entry's **deposit time**: when the content now at its
    Entry Path was deposited into the Library, as a signed count of whole
    seconds from the Unix epoch, the form `mtime` takes. A **deposit** is
    putting new content into the Library, and whether content is new is decided
    by its hash (FM-9): adding a file is a deposit, and so is adding a file
    again at a path a deletion emptied; replacing one's content (`update`,
    PK-11, PK-12) is a deposit when the replacement's `hash` differs from the
    replaced Entry's. An operation that puts no new content in is not a deposit
    and carries the time forward: a rename keeps it on the Entry it renames, and
    a new Entry that carries an existing Entry's content — a Pack rewrite
    (PK-10), a one-file Entry a freeze absorbs with the same hash (PK-13), an
    `update` whose replacement has the same hash as the Entry it replaces, a
    key-lost Entry's included (KL-17), a repack or compaction — copies that
    Entry's `deposited_at`. A restore is not a deposit either: it recovers each
    Entry's time from the checkpoint and records exactly as it recovers the
    current path (RV-1). Any future way of putting content into the Library is a
    deposit too, under this same definition.
  - The device that builds the record carrying a deposit stamps it with its own
    clock, and nothing corrects for skew between devices: the value says when
    that device saw the content enter the Library, not when every device
    agreed it had. A batch is stamped once, as it is prepared, and a rebase
    carries the stamp onto the newer head unchanged (CP-4).
  - The deposit time is a separate axis from `mtime` and `btime`, which
    describe the original file and travel from it: a photograph taken years ago
    and deposited today carries an old `mtime` and today's `deposited_at`. It
    is required in every entry map an addition carries, and a reader rejects a
    map without it rather than reading an Entry with no deposit time. It is the
    catalog's value and none of the Container's, so FM-9's meta section does
    not carry it: a Container records what was captured when it was written,
    and a rewritten one would otherwise mix that with a value the catalog holds
    now. It sits beside `path`, which is a current value too.
  - `object_ref` is the Storage's own identifier for the Container's object —
    the same value whichever device reads it — carried as a cache so that a
    device can fetch the Container without looking its name (FM-3) up on
    Storage first. It is never evidence of membership: a lookup of the name
    re-derives it, and a reader that cannot open the object it names falls back
    to the lookup rather than failing the replay. FM-16 carries the same field in the same sense.
  - No Key Envelope ever appears in a record: the committed Keyring is the
    only Storage home of the keys that open Containers (CP-11, CP-12).
  - `additions` is ordered by Container ID, compared as the 16 raw bytes, and
    `removals` likewise; the `entries` of an addition keep the order of the
    Container's own entry table, which is the plaintext stream order FM-9
    fixes. One Library state therefore has one encoding: two devices
    committing the same batch produce the same map, and a record does not
    change its bytes because a writer held its additions in a different
    order.
  - Because an addition's `entries` keep the order of the Container's entry
    table, each one carries its entry number implicitly, by its position
    (FM-9): the first is number 0, and so on without gaps. No field states
    it.
  - Each element of `renames` is a map of `container` (the 16-byte Container
    ID), `entry` (the entry number, FM-9), and `path` (the Entry's new current
    Entry Path, NFC per EP-1). The path it leaves is not carried: the catalog
    holds it, and a second copy would be a second statement that could
    disagree.
  - `renames` is ordered by Container ID, compared as the 16 raw bytes, and
    then by entry number, and no two elements name the same
    `(Container ID, entry number)`. Every `path` is a valid Entry Path (EP-1,
    EP-2) and does not lie under the top-level component `.coffret-derived`,
    which coffret reserves for derived Entries. A reader refuses a payload
    that breaks any of these, as below, since the record alone shows each.
  - The rest of `renames`' rules depend on the catalog the record is applied
    to, and are held where it is applied: a record that breaks one is refused
    there whole, and none of it is applied. Each element names a Container that
    is current immediately before the record and is not among the same
    record's `removals`, and an entry number inside that Container's table;
    the Entry it names is not a derived Entry, since derived Entries are not
    renamed by this version; and its `path` differs from the Entry's current
    path. The state after the record — its removals taken out, all its renames
    applied at once, its additions added — satisfies EP-5, so a swap of two
    names is one valid record. A record's own additions write their own
    `path` and are never targets of its renames. A rename changes the Entry's
    current path alone: its captured path is what its Container recorded and
    stays so, which is why an Entry that stood at its captured path carries
    the path it leaves as its `captured_path` afterwards. An Entry renamed
    back to its captured path carries no `captured_path` afterwards, by the
    present-if-and-only-if-it-differs rule above.
  - A reader verifies those orders and rejects a payload that is not in them
    rather than sorting it into shape: a record that arrived out of order was
    written by something that does not follow this rule, and repairing it
    would hide that while leaving the two encodings of one state in
    circulation.
  - The maps are forward-open on FM-9's terms: a reader ignores fields it
    does not know, adding a field only increments `schema`, and a reader
    accepts any `schema` of 4 or above and rejects anything lower. A record of
    an earlier schema carries Entries without a deposit time, which no reader
    may make up, so a Library holding such records is refused rather than read
    and is recreated rather than migrated. Schema 5 adds `library_name`; a
    record of schema 4 carries none and reads as a record that names nothing.
    Schema 6 replaces the single Keyring tuple with the two segment lists.
  - `renames` and `deposited_at` are must-understand on FM-9's terms. A reader
    that ignored `renames` would take the record's removals and additions and
    keep the renamed Entries at their old paths; one that ignored
    `deposited_at` would hold a catalog without deposit times and could commit
    records no reader of this schema accepts. So every record of the whole-Keyring form
    carries `required_schema` of 4, whatever it adds or renames — the record at
    generation 0 included, since a reader that applies it may commit next.
    The segment lists are must-understand too: a reader that ignored them
    would hold no Keyring for the commit, and one of schema 5 reads a tuple the
    record does not carry. So every record of schema 6 carries
    `required_schema` of 6, and a reader of schema 5 stops at it as needing a
    newer build rather than refusing it as malformed.
    Absent, `required_schema` stands for 2, the floor every reader that knows
    the field shares. A reader reads `required_schema` before anything else the
    record holds and refuses a record naming a schema above the one it
    implements, as needing a newer build; a replay or a catch-up that meets it
    stops there, with every record before it applied and none of it. A reader
    also refuses, as malformed, a record of schema 4 or above whose
    `required_schema` is absent or below 4, and one of schema 6 or above whose
    `required_schema` is below 6.
  - `library_name` is not must-understand: a reader that ignored it would apply
    every record faithfully and lose only the Library's name. So it raised
    `schema` and not `required_schema`, which stays 4 on every record of
    the whole-Keyring form, the ones carrying a name included.
- **FM-16.** An Index Snapshot — ordinary (`0x03`) or activation (`0x04`) — is
  a **manifest** and the **pieces** it lists. The manifest is the object at
  the Snapshot's own name (`idx-<generation>`, or `head-<generation>` for an
  activation, FM-12), and its payload is a CBOR map with: `schema` (= 6); the
  checkpoint the Snapshot stands at — `head_generation`, `journal_generation`,
  `next_commit_slot` (the same opaque token FM-15 spells, absent where the name
  is the slot), and `keyring_segments`, the live Keyring segments (KL-20), each
  element the adoption tuple FM-15's `keyring_added` spells (CK-1, CK-2, CK-3);
  `pieces`, an array naming every piece, each element a map of `first_path`,
  the Entry Path the piece's range starts at, `generation` and `digest`, the
  two variable parts of the piece's name (FM-12), and `entry_count`, how many
  Entries the piece holds; `library_name`, the Library name the records the
  checkpoint stands on left (FM-15), absent where none of them carried one;
  and `required_schema` (= 6). A piece (`0x05`) is a CBOR map with: `schema`
  (= 1); `containers`, an array of the Containers its Entries belong to, each
  element `id`, `kind`, `ciphertext_hash`, `ciphertext_len`, and optional
  `object_ref`, as FM-15's additions spell those fields; and `entries`, an
  array of its Entries, each element the entry map an addition carries —
  `path`, `mtime`, optional `btime`, FM-9's optional `captured_path`,
  `offset`, `size`, `hash`, optional `mime`, optional `derived_from`, and
  `deposited_at` — plus `container`, the 0-based index of the owning element
  of the piece's own `containers`, and `entry`, the Entry's entry number in
  that Container (FM-9). A Snapshot is a checkpoint of the catalog, so it
  spells those three the catalog's way, carries `captured_path` where it
  differs from `path`, and carries each Entry's deposit time as the records
  left it, for the reasons FM-15 gives. The Master Key epoch of the
  checkpoint (CK-3) is the field FM-13 gives every payload, so it is not
  repeated inside. The ordinary and the activation kind share the manifest's
  schema. Every field, at every level, is carried under the field number the
  registry gives it in its map kind, on FM-9's terms. *(Form: test)*
  - The pieces together hold every current Entry, each in exactly one piece.
    A piece holds a contiguous range of Entries in Entry Path order (EP-3):
    from the Entry at its `first_path`, which is its first Entry's path, up to
    and not including the `first_path` of the next element of `pieces`. A
    reader verifies that `pieces` is in `first_path` order, strictly — which is
    what makes the ranges not overlap — that every element names a piece of at
    least one Entry and a `generation` no later than the manifest's
    `head_generation` — in an activation Snapshot, equal to it, since the
    rotation writes every piece the activation lists (FM-13) — and, for each
    piece it reads, that the piece
    holds `entry_count` Entries, that its first Entry is at `first_path`, and
    that none is at or past the next piece's `first_path`. It refuses a
    manifest or a piece that breaks any of these rather than repairing it, for
    the reason FM-15 gives. A Library of no Entries has a manifest of no
    pieces.
  - Where a writer cuts the Library into pieces, and how many Entries it puts
    in one, are the writer's parameters and no part of this format: a reader
    checks only the order and the ranges above. The parameter this version is
    built around is some two thousand Entries a piece, cut where it keeps a
    piece unchanged across checkpoints that do not touch its range.
  - A piece is self-contained: it carries its own table of the Containers its
    Entries belong to and no others, and no index into a table of the whole
    Library, so a piece is read without anything but the piece. A reader
    rejects a piece listing a Container none of its Entries belongs to, so one
    range has one encoding. A Container whose Entries span two pieces is
    listed in each, with identical content, and a reader refuses two pieces of
    one Snapshot that record one Container differently: they are two
    statements about one Container, and neither is chosen.
  - A piece's content never changes once made: it is written again only
    under the same name with the same content, where Storage has lost it
    (CK-8), and removed only by `prune`, once the Snapshot it rests on does
    not list it (CK-6). A checkpoint that leaves a range as
    an earlier checkpoint wrote it lists that earlier piece, under the name it
    was written under, so a checkpoint uploads only the ranges that changed.
    The pieces are written before the manifest, and the manifest last, by the
    conditional create that decides the checkpoint (CK-10, CK-11), so a
    manifest names pieces that are there.
  - A piece's **digest** is the BLAKE3-256 keyed hash, under the piece-name
    key (KD-4), of the piece's payload map without `master_key_epoch`, in the
    deterministic CBOR encoding RFC 8949 §4.2.1 defines — definite lengths,
    shortest-form arguments, and every map's keys ordered by their encoded
    bytes — spelled as 64 lowercase hex characters. It is taken over the map as
    the payload carries it, fields a reader does not know included, and
    re-encoded deterministically, so one content has one digest however a
    writer spelled it and whichever schema wrote it. A reader recomputes it
    from the piece it opened and refuses a piece whose digest is not the one
    its manifest names it by. The digest is keyed so that the Storage
    provider, which sees every name, cannot confirm a guess at a piece's
    content by digesting the guess. A Master Key rotation draws a new Master
    Key (KD-1), so the pieces of a new epoch have new digests and new names,
    and no name says that two epochs' pieces hold the same content.
  - A Snapshot's Keyring is the live segments, not one tuple, and their union
    is the key table (KL-20). `keyring_segments` is ordered by generation,
    strictly, and a reader verifies that order.
  - An Entry names its Container by index rather than by ID because a piece
    holds far more Entries than Containers, and the 16-byte ID would otherwise
    be repeated once per Entry.
  - `entry` is carried because `entries` is in Entry Path order, which loses
    the position an addition carried implicitly (FM-15). No two Entries of a
    Snapshot — in one piece or across pieces — name the same `(Container ID,
    entry number)`, and a reader rejects an element that lacks `entry`.
  - `deposited_at` is required in every element, as in an addition's entry
    map, and a reader rejects an element without it rather than restoring an
    Entry with no deposit time (FM-15).
  - `containers` is ordered by Container ID and `entries` by the canonical
    UTF-8 bytes of the Entry Path (EP-3), so one Library state has one
    encoding and a reader can answer a prefix range over `entries` by binary
    search instead of a scan. A reader verifies both orders, verifies that
    every `container` index names an element of `containers`, and rejects an
    out-of-order or dangling payload rather than repairing it, for the reason
    FM-15 gives.
  - An activation Snapshot additionally carries `base_head_generation`, the
    generation of the head whose commit slot the activation consumed and
    whose writers it thereby fenced (CP-3, MR-2), and `activation_slot`, the
    Storage's opaque token for that slot in the form FM-15 gives every slot.
    The two fields are the activation kind's alone: an ordinary
    Snapshot carrying either is rejected, and an activation Snapshot lacking
    `base_head_generation` is rejected. `activation_slot` is not what tells
    the two kinds apart, because a name-keyed Storage persists no token at
    all (CP-2); the kind rides in the authenticated header (FM-11), and
    `base_head_generation` is the payload field that must agree with it.
  - The activation Snapshot is a manifest too, and the rotation it activates
    writes its pieces under the new epoch's keys (FM-13). Kept whole, it would
    hold the Library to the whole form's ceiling at every rotation (FM-11),
    and its catalog has to be rewritten under the new epoch in any case. It is
    a checkpoint candidate under `head-` as before (FM-12, CK-9).
  - `activation_slot` is the Snapshot's evidence that it consumed the base
    head's slot: on a Storage that mints identifiers a reader compares it with
    that head's `next_commit_slot` and rejects a mismatch, which is what makes
    the fencing checkable after the fact rather than only at the moment of the
    conditional create (MR-2). On a name-keyed Storage the field is absent and
    the head-chain name carries the same evidence (CP-2, FM-12). The comparison
    needs the base head, which the payload alone does not carry, so it belongs
    to the caller that fetched both and not to a decoder.
  - A Snapshot carries no device state (CK-7): no local root mappings, no
    local paths, no record of which Entries a device has materialized, and no
    record of which checkpoint object this Index adopted. That last one is
    the Index's own provenance rather than Library content, so it is never
    encoded and a decoded Snapshot reports none.
  - `captured_path` is present if and only if it differs from `path`, and a
    reader rejects one present and equal, as FM-15 has it for a record.
  - `library_name` is spelled and held to the rules FM-15 gives it. A device
    that adopts the Snapshot takes the name it carries — and none, where it
    carries none — so a device that catches up from a checkpoint alone, the
    records before it pruned, still reads the Library's name.
  - The pieces and the live segments are must-understand on FM-9's terms: a
    reader that ignored them would hold a checkpoint with no catalog and no
    Keyring. So every manifest carries `required_schema` of 6; a reader refuses
    a manifest naming a schema above the one it implements as needing a newer
    build, and refuses as malformed one of schema 6 or above whose
    `required_schema` is absent or below 6.
  - **The whole form.** A Snapshot of schema 4 or 5 is **whole**: one object at
    the Snapshot's name carrying, beside the checkpoint, `containers` and
    `entries` for the whole Library, spelled as a piece's are, and in place of
    `keyring_segments` the one committed Keyring tuple — `keyring_generation`,
    `keyring_replica_count`, and `keyring_set_digest`, spelled as FM-15's
    whole-Keyring form spells them. A reader takes a whole Snapshot as the Snapshot a
    manifest and its pieces would assemble into, its one tuple the one live
    segment (KL-20), so a Library checkpointed before pieces is read without a
    rewrite. A reader of the whole form alone refuses a payload naming a
    `required_schema` above 5 as needing a newer build. No checkpoint writes
    this form any longer; a Library checkpointed in it moves to manifests at
    its next checkpoint (CK-8).
  - The maps are forward-open on FM-9's terms, as FM-15's are, and a reader
    adopts a Snapshot of `schema` 4 or above and rejects anything lower. A
    Snapshot of an earlier schema lacks the deposit time of every Entry it
    lists, and so do the records it checkpoints, so nothing could supply one:
    the Library holding it is refused, as one holding such records is
    (FM-15). Schema 5 adds `library_name`; a Snapshot of schema 4 carries none
    and reads as one naming nothing. Schema 6 is the manifest. A piece of
    `schema` 1 or above is read, and of 0 is refused.
- **FM-17.** A Keyring replica's payload (kind `0x02`) is a CBOR map with:
  `schema` (= 1); and `mapping`, the generation's **key table**: from each
  Container it covers to the key status the committed control state records
  for it (KL-7). The key table is serialized as the field `mapping`, a name
  that predates the term. A Keyring generation is one **segment** of the
  Library's Keyring, and what it covers is its range: a segment holds the
  elements of the Containers one commit added (FM-15), or of the segment it
  replaces, rather than of every current Container, and the Library's key
  table is the union of the live segments (KL-20). A generation written before
  segments holds every current Container, and is read as the one live segment
  it is. Each element of `mapping` is a map of `id` — the
  16-byte Container ID as a byte string — and exactly one of `envelope`, that
  Container's 72-byte Key Envelope (FM-14) as a byte string, or `key_lost`
  (= `true`), the explicit key-lost marker recording that the committed control
  state has no reachable envelope for it (KL-7). The header carries the
  Keyring's generation and the replica position, and the payload carries
  `master_key_epoch` (FM-11, FM-13), so none of the three is repeated here —
  which is why every replica of one generation carries an identical payload
  (KL-6) and two of them differ only in their header and their nonce. Every
  field, at every level, is carried under the field number the registry gives
  it in its map kind, on FM-9's terms. *(Form: test)*
  - A reader rejects an element carrying both `envelope` and `key_lost`, and one
    carrying neither. A Container is mapped to exactly one of the two: the marker
    records that no envelope is reachable, so an element carrying one beside an
    envelope contradicts itself, and an element carrying neither maps its
    Container to no state at all. A `key_lost` spelled `false` is rejected as
    well, and is never read as an absent marker: the marker's presence is what
    records the loss, so `false` is a spelling of the field this rule does not
    define, and taking it for an absence would give an envelope's presence two
    spellings.
  - `mapping` is ordered by Container ID, compared as the 16 raw bytes. A reader
    verifies that order and rejects a payload not in it rather than sorting it,
    for the reason FM-15 gives. The same check catches a repeated ID: one
    Container has one element, so an ID that does not *strictly* follow its
    predecessor names a Container twice.
  - `set_digest` is not a field of this payload. It is the BLAKE3-256 of the
    `mapping` array alone — the array exactly as it appears in the payload, in
    Container ID order — spelled as the lowercase hex text that a replica's
    object name (FM-12) and the commitment tuple a commit selects (CP-10, KL-3)
    both carry it in. A reader computes it from the decoded `mapping` and
    compares it with the name it fetched the replica under, which is the digest
    half of KL-1's validity check.
    - The bytes hashed are the deterministic CBOR encoding of that array as
      RFC 8949 §4.2.1 defines it: definite-length arrays and maps, shortest-form
      arguments, and the map keys of each element ordered by their encoded
      bytes. The map keys are the field numbers the registry gives the
      element's fields, each encoded in one byte, so their encoded order is
      their numeric order — which puts `id`'s field number before
      `envelope`'s or `key_lost`'s. Nothing else about the payload is
      byte-normative (a reader takes any valid CBOR spelling of the fields,
      FM-9), so this rule fixes the encoding the digest is taken over rather
      than leaving it to a serializer's choice.
    - Putting the digest inside the payload would make it cover itself. Leaving
      it out is what lets one definition serve the name, the commitment, and
      KL-1 at once.
  - The order is what makes that shared definition work at all: one key table
    is one byte string and therefore one `set_digest`, whichever device wrote it.
    Two devices preparing or repairing the same generation therefore write the
    same `mapping` bytes, and so name the set by the same digest (KL-14) — the
    objects they store still differ, each sealed with a random nonce of its own
    (FM-11). A commitment thereby names an exact content rather than a
    particular writer's spelling of it (KL-1, KL-3).
  - That the live segments together cover every current Container exactly
    once is KL-7's obligation and KL-20's, and not a shape this rule can check:
    a reader of one replica sees a key table, not the Library the key table is
    supposed to cover. What this rule checks is what makes those bytes a key
    table at all. An element of a Container that is no longer current may stay
    in a segment, which is never rewritten to drop it, and is ignored
    (KL-20).
  - How many elements a writer puts in one segment, when it coalesces
    small segments into one, and when it rebuilds a segment out of its current
    elements, are the writer's parameters and no part of this format, beyond
    FM-15's bar on merging or rebuilding in a commit that adds no Container. The
    parameters this version is built around are 4,096 elements a segment;
    merging small segments — each holding fewer than half that — once more
    than 16 are live, smallest first; rebuilding a segment more than half of
    whose elements are of Containers no longer current; and carrying over, in
    one commit, at most 4,096 current elements from the segments it merges and
    rebuilds together, so that its Keyring upload stays about one segment's
    worth beside the segments its own additions fill. What does not fit stays
    live for a later commit that adds a Container, so more than 16 small
    segments may be live for a while.
  - The maps are forward-open on FM-9's terms, as FM-15's are.
- **FM-18.** A Library's Storage Objects live flat in one **app folder**, whose
  name is `coffret-` followed by the **Library ID**: 64 bits drawn from a
  CSPRNG when the Library is created, spelled as 16 lowercase hex characters.
  The folder holds every object of that Library — Containers (FM-3) and
  control objects (FM-12) alike — each directly in it under a name of its own,
  so one name identifies one object within it. On a Storage that mints
  identifiers that holds only as far as the exclusions do: two control
  objects there share a name only where one did not hold, and a reader
  refuses such a Library rather than read one of them (CP-3, FM-12). The one
  thing nested inside is the trash a Storage with no trash of its own keeps in
  a reserved segment of the folder, which no live name is ever looked for in.
  On a Storage that keys objects by name rather than holding folders, the app
  folder is the key prefix `coffret-<library id>/`, placed under the base
  prefix its Storage location configures — either empty or ending in `/`.
  *(Form: test for the folder's name and prefix and their derivation from the
  ID; prose for the rule on renaming below — it binds the user rather than
  coffret)*
  - The ID is drawn independently of the [Master Key](../../concepts/master-key/)
    and of everything derived from it, so rotating the Master Key leaves the
    folder's name alone (MR-1): a name that moved at a rotation would strand
    every other device configured against it, and one derived from key material
    would put a function of that material in a name Storage can read.
  - The ID is configuration a device keeps for the Library, not key material,
    so it is not carried in the Recovery Code (KD-11) — which is what keeps a
    Recovery Code short enough to write down.
  - A device holding nothing but a Recovery Code therefore finds the folder by
    listing the `coffret-*` names at the Storage location and keeping the one
    whose Keyring authenticates under that code's Master Key (KL-1, RV-3). That
    is the whole purpose of the `coffret-` prefix; where the folder itself sits
    — which parent folder, which base prefix — is the location's configuration,
    and coffret never reads that parent for anything but creating its folder
    under it.
  - The app folder's name is how a Library is found, and a user does not rename
    the folder. Outside the devices already configured for the Library, the name
    is the only place its ID is kept: a device joining the Library reads the ID
    from the folder it is handed, and a device holding only a Recovery Code
    enumerates `coffret-*` names for it. A renamed folder is therefore found by
    neither, and how a device already configured behaves toward one is not
    specified.
- **FM-19.** Every unsigned integer format v1 carries in 64 bits is below 2^63:
  a control header's `generation` (FM-11), and every CBOR unsigned integer of a
  meta section (FM-9) or a control payload — `schema`, `pad_len`, `offset`,
  `size`, `prev`, `head_generation`, `journal_generation`, `keyring_generation`,
  `base_head_generation`, `master_key_epoch`, `ciphertext_len`, `container`,
  a Keyring segment's and a piece reference's `generation`, each element of
  `keyring_removed`, and `entry_count` (FM-13, FM-15, FM-16, FM-17). A writer never produces a larger one, and a
  reader rejects an object carrying one as malformed. A map key is not such a
  value: a field number the registry does not give its map is ignored whatever
  its size (FM-9). *(Form: test)*
  - The bound is 2^63 because the value then fits the widest integer many hosts
    have — a signed 64-bit one. An implementation keeping a catalog in a
    database whose integer columns are signed, or reading the format from a
    language with no unsigned integers, holds what the format says without
    reinterpreting a sign. Nothing the format counts approaches the bound: a
    generation counts commits or Keyring sets (FM-13), an epoch counts Master
    Key rotations, and an offset counts bytes within one Container's plaintext
    stream, of which 2^63 is eight exbibytes, so the range above buys no
    Library anything.
  - The bound covers positions as well as counts. An entry's end,
    `offset + size`, is a position in the plaintext stream and is below 2^63
    too (FM-9), so every extent ends inside that stream's address space.
  - A control object's name spells its generation in decimal (FM-12). A name
    spelling a generation this format does not admit names no object, and a
    reader refuses such a name as it refuses one with a leading zero.
  - The Master Key epoch is bounded wherever it is spelled and not only in the
    payload field FM-13 gives it: the eight bytes a Recovery Code carries it in
    (KD-11) and the eight a stored Master Key holds it in (KD-9) carry an epoch
    below 2^63 too, and a reader refuses a larger one there as it refuses the 0
    that numbers no epoch. An epoch is one number, and it does not change range
    with the thing carrying it.
  - Fields this format already spells in fewer bits — the header's replica
    position and replica count (FM-11), and the `keyring_replica_count` and
    `replica_count` a payload states that same count in (FM-15, FM-16) — are
    bounded by their own width
    and need nothing from this rule, which is about the 64-bit ones.
