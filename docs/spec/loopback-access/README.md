# Loopback Access

Rule prefix: `LA`. Who a server serving a Library answers, and how it knows:
the interface it listens on, the key it draws as it starts and publishes into
the Library's own directory, the fences every request passes before a route
sees it, the budgets one request carrying files in is taken within, the one
server at a time that serves a Library on a device, the drop the desktop app
takes by path and holds for one import, and the account of the
work it runs that it holds for as long as it runs. Then the **explorer host**
in front of it: the process on the same device that serves the explorer's page
and forwards that page's `/api` requests to the server with the server key
attached, the one authority it answers to, the **browser token** it admits a
browser by, and the one-time **launch ticket** a browser exchanges for that
token.

LA-1 to LA-12, with LA-30 and LA-31 for the move of files and folders,
LA-46 for the preview of a deletion and LA-49 for that of a freeze, are
the contract of the server itself, LA-13 to LA-21 the
contract of the explorer host, LA-22 to LA-25, with LA-50 and LA-51 for
joining a Library, that of the desktop app's
**Passphrase door**: a listener of the app's own that serves the page a
Passphrase is typed into and takes what that page submits, and LA-26 to LA-29
that of the **import**: the files a drop onto the explorer's window in the
desktop app let go of, or its + picked, walked on the device by their paths,
held under a
one-time **drop handle**, and carried into the Library by a request that names
the handle and never a path. LA-32 onwards are the server's again: how a
**reader** — the explorer's sheet over the file the tree's focus is on — reads
on from one folder into the next, and reads ahead of itself without setting a
folder coming, and what reading on and reading a file read of the Index
(LA-48); from LA-34, how a person **stops** an add, a freeze or a
fill before it commits, and what a stopped add leaves; which set of
colours this device's explorer is drawn in, which the server keeps as the
device's own state (LA-38); and what the whole Library comes to, counted out
of the catalog for the explorer's details of the Library itself (LA-39); what
one folder holds, every folder of the Library, and what reading a folder, the
Library's totals and its folders costs (LA-44, LA-47, LA-45); and
which rows a tree filtered by a name or by the most recently deposited books
keeps (LA-40 to LA-42); and what this device's explorer last had its tree
filtered by, kept beside the colours as the device's own state (LA-43). The
two credentials never cross: the server key is what the host shows the server,
a browser token is what a browser shows the host, and neither of the two
accepts the other's.
Nor does the door's token stand for either.

Concept background: [Library](../../concepts/library/),
[Passphrase](../../concepts/passphrase/).

## Rules

- **LA-1.** A server serving a Library listens on the loopback interface
  alone, so the Library's plaintext is never offered to another machine on
  the network. *(Form: prose — a property of the address the binary binds,
  which no test over the server's own answers can observe; honored by
  construction and review.)*
- **LA-2.** Reaching that socket is not authorization. Every request is
  authorized before any route sees it, reads exactly as mutations are,
  because what a read answers with is the Library. *(Form: test)*
- **LA-3.** The server draws a key as it starts, from the operating system's
  CSPRNG, and writes it owner-only into the Library's own directory on this
  device. A caller shows it in a header. The boundary is therefore the
  operating system's file permissions: a caller that can read the file is a
  process of the account that owns the Library. A page in a browser cannot
  read the file and is never handed what is in it; what a browser holds
  instead is a browser token, which only the explorer host accepts and which
  the server refuses like any other wrong key (LA-15). *(Form: test)*
- **LA-4.** The key is one running process's. It is drawn afresh at every
  start and nothing carries from one process to the next, so a key that
  leaked is spent when its server stops and a file a killed server left
  behind admits nobody. A second server for the same Library never reaches the
  point of publishing one at all (LA-8). *(Form: test)*
- **LA-5.** A request is admitted only where it names the authority the
  server actually bound, carries that key, and does not admit to coming from
  another site. A key that is shown and is wrong is answered exactly as no
  key at all, and the refusal names neither the key shown nor the one
  expected. It may name the address the server bound, which is an address the
  caller has already reached. *(Form: test)*
- **LA-6.** The server key is never on a URL and never in a cookie: a URL is
  written down in referrers, histories and access logs, and a cookie is
  attached by the browser to requests the page never made — which is what
  LA-5's third fence exists against. It never reaches a browser at all
  (LA-3). A browser's own credential is held to the same line: a browser
  token travels only in an `Authorization` header, and a launch ticket only in
  the fragment of the URL the explorer's page is loaded from — a fragment no
  request carries, and which the page removes as it reads it — in the launch
  file that holds that URL where the page is opened in a browser (LA-21), and
  in the `Authorization` header of its exchange (LA-16). *(Form: test)*
- **LA-7.** The shown key is compared against the expected one without
  stopping at the first byte that differs. *(Form: prose — a timing property
  of one comparison, which no test over the verdict can observe; honored by
  construction.)*
- **LA-8.** One server at a time serves a Library on a device. A server takes
  an exclusive advisory lock on a file in the Library's own directory before it
  opens the Library, and a start that finds the lock held is refused: the
  server already running keeps its key, its callers and its hold on the
  Library, and nothing about it is disturbed. The lock is the operating
  system's, so it is released however the holding process ends — a killed
  server leaves a lock nobody holds, and the next start takes it (LA-4). The
  refusal names the Library and, where it can, the process already serving it,
  and never the key or the file it is in. A device that moves a Library's
  directory to the one its ID names — a command as it opens the Library, or a
  server before it takes its own lock — takes the same lock for the move and
  holds it across the rename, writing nothing beside the Library while another
  holds it; where the lock is held, the directory is not moved. The lock file
  records which holds it — a server, or a move — beside the holder's process,
  and a server starting while a move holds the lock is refused with a sentence
  saying the Library's directory is being moved and that the start can be made
  again once it has, not that a server is serving the Library: nothing is to be
  stopped. A server lets the move's lock go before it takes its own where the
  directory now is, and a start that takes it in between refuses that server as
  it would any second one. *(Form: test)*
- **LA-9.** One multipart upload — the request a browser's drop carries
  files into the Library in — is taken within three
  budgets of this server's own: at most 64 GiB across the whole request,
  framing included; at most 1 GiB of file content in any one **part** — one
  field of the multipart body such a request carries; and at most 65,536
  parts, counting every part the request carries and not only the ones
  that name a file. What they bound is one HTTP request arriving on this
  device's loopback socket, and nothing beyond it: not what one drop should
  be, since one gesture in the explorer — a book, several volumes added at
  once, a folder of photographs — is one request however many files it
  carries. The two byte budgets carry most of that bound; the count guards
  against what they cannot see, a request of countless tiny parts, each a
  name to check and a file to land and none bringing enough bytes to pass
  either. They put no number on
  how large a file may be, and no rule elsewhere puts one there: an Entry
  larger than a Pack's size target is a Pack of its own rather than a file
  refused (PK-3). What the format bounds instead is how much a Container's
  entry table or a Library's checkpoint comes to (FM-2, FM-11), and never
  the size of any one Entry. What this server has that the Library has not
  is a socket, on which somebody who is not the explorer can send whatever
  they like for as long as they like; these budgets bound that. An import
  carries no file's bytes in its request, and is bounded instead as LA-28
  says. *(Form: test
  for the three budgets, which a case can drive a server within; prose for
  what they are not — that no bound on a file's size exists elsewhere is a
  claim about the rest of the system rather than about any answer this server
  gives, honored by construction and review.)*
- **LA-10.** An upload that passes one of LA-9's budgets stops where it
  stands. It is the request that is refused and not a file: the parts behind
  it are never looked at, no answer lists them, and the server answers in the
  middle of what the caller is still sending rather than reading out a request
  already known to be more than it takes. What landed before it stays in the
  folder with nothing armed behind it, and the part it stopped at leaves
  nothing — neither a file under a final name nor the scratch name its bytes
  were going to (EP-11). Where one part passed a budget on its own, the
  sentence names that part, because whoever dropped hundreds of files has
  nothing to act on until they know which one; the record beside it says which
  budget was passed and never the name (EL-1). *(Form: test)*
- **LA-11.** Before a part of an upload is taken, the server asks the volume
  this device's mapped folder is on whether it has room for what is still
  coming, and refuses the drop where it has not; an import asks the same of
  each file it takes (LA-28). It is asked of each part that names a
  file, once the scratch its bytes are going to stands (EP-11) and before a
  byte is written to it, so the volume asked about is the one those bytes will
  land on, and a drop that would run the disk out is refused while there is
  still room to refuse it in. What is still coming is what the request
  declared it was bringing less what has landed, and one part's ceiling
  (LA-9) where it declared nothing: a caller that streams without saying how
  much is not refused for that, and is asked for the room one part could take
  instead. It is a courtesy fence and not a quota: nothing is reserved, nothing
  is accounted for, and the answer is only what the volume said a moment ago.
  A volume that cannot be asked at all refuses the request rather than opening
  the fence. The refusal is this device's own state rather than anything the
  caller did, and how much room the disk has stays out of the sentence and
  goes in the record (EL-1). *(Form: test)*
- **LA-12.** What a server holds about the work it runs — which fill, sync, or
  freeze is running and how far it has got, which folders wait behind it, which
  moves it has accepted and not yet ended (LA-31), what
  the last run of each kind came to, and a **log** of the work it has finished
  — is the running process's own state. The log holds every fill, sync,
  freeze, deletion, and move that ended (LA-31), every catch-up the explorer asked for (CK-9) — landed, with
  what it came to, or refused, with what refused it — every add a person
  stopped (LA-36), every folder a queue threw away, and every file a reader
  asked for and was refused, newest first. A catch-up the server makes on its
  own — as it starts, after a reconnect, or for a fetch that met a stale
  catalog — is not logged, and neither is one refused before it began because
  the Library is locked. A sync or a freeze a person stopped through the adds it carried is
  logged as those adds and not as itself; a freeze of a folder somebody asked
  to have packed, and a fill, stopped by a person — a book or a folder
  stopped while it waited in its queue among them — are logged as
  `cancelled` (LA-35), and a book holding adds that somebody had also asked
  to have packed, or that was still owed a pack since a run of it stopped
  (LA-36), stopped on its line, is logged as its stopped adds and as
  a `cancelled` freeze of its folder, so whoever asked sees what became of
  that request. A move has no last run in the running state. A refused file is
  left out when it was a peek or a read ahead (LA-33), or when what refused it
  was the Library being locked or the catalog holding no such Entry. The log drops the oldest entry
  past a fixed count, but keeps a failure past that count until a later run of
  the same work ends and settles it — for a refused file, the same file asked
  for again; for a refused catch-up, the next one the explorer asks for —
  and never holds more than a fixed ceiling, the oldest going first past it.
  A freeze refused whole because a file it selected would make a path both a
  file and a folder (EP-6) is no failure, but a later freeze of its folder
  that asks for every file it asked for settles it the same way, since that
  freeze is what its line asks for — its second attempt, which asks for those
  files and for the files of the folder no Entry stands at yet (PK-17); a
  freeze of other files of the folder, a later drop's, settles nothing of it.
  A run is in the log by the time any answer reports it over:
  a server logs a run as it publishes the run's end, so no page reads a run as
  ended that the log does not yet hold. The server serves the log, beside the
  work running now and how far it has got, to an authorized page alone
  (LA-2). It lives exactly as long as the process: a server started
  afterwards answers with no run under way, nothing waiting, no last outcome,
  and an empty log, and work a stopped server had waiting is done only once
  something asks for it again.
  The one recorded exception is a drop's choice of a Pack, which the drop
  writes on the device as a reservation before its first file lands and marks
  received once its last has (PK-17): a server takes every received
  reservation up once its start-up catch-up has finished, and again once the
  Library is unlocked in place, in the order they were made, so a book a
  stopped server was packing is packed rather than left for a sync to carry in
  one file at a time. A reservation whose drop the stopped server was still
  receiving is kept rather than taken up, and the next drop onto its folder
  continues it, so the book that drop finishes is packed as one rather than as
  the part that had landed and a second Pack of the rest. Which reservations a
  drop is still receiving into — live (PK-17) — is the process's own state like
  the rest, so a server started afterwards holds none live.
  Every answer about that work carries an identifier the process draws as it
  starts, so a browser holding what one process told it can tell that account
  from the next process's. What such work does that lasts is recorded by the
  work itself, under the rules for it — a materialization record (EP-10), a
  commit (CP-1), a pending row a run leaves for the next settle (OC-2), a
  reservation a drop leaves for its `freeze` (PK-17) — so a
  server that stops loses the account of what this device was doing and none
  of the record of what it has. A server started afterwards finishes what such
  a record proves: the catch-up it makes as it starts, where it lands,
  completes a batch whose record landed and whose refresh did not (OC-7), so
  the files that batch carried in are this device's before the server answers
  anything. *(Form: test for what the log holds, keeps, and drops, for the
  page it is served to, and for what a server started afterwards answers;
  prose for a run being in the log by the time it reads as over, honored by
  construction: the run's end and its log entry are written under one lock;
  prose for that account, the log included, reaching no file — the catalog, the
  Library's directory, Storage — which is an absence claim over the device's
  files, honored by construction: the account is held in memory, in no
  serialized structure.)*
  - A run's reported status and its refusal go together: a fill, sync, or
    freeze whose status is `stopped` — it failed — carries the refusal that stopped it —
    whatever refused the run, be it Storage, a Library locked before the run
    began, this device's own disk, or the worker ending without an answer —
    and a run in any other status carries none, `cancelled` — a person
    stopped it (LA-35) — among them. The catalog answers the same
    way: it stands `behind` exactly when it carries the refusal that stopped
    the last catch-up. A run a later one displaced from the record is
    one that had stopped, so it is reported as `stopped` and always with its
    refusal. *(Form: test)*
  - A sync, a freeze, and a deletion each own this device's pending work for
    the whole of a run (OC-2), and a move (LA-31) takes the same turn from its
    catch-up to its last relocation. Within one server they take **turns** at it
    rather than refusing each other: a run armed while another holds the turn
    waits, and the turns go in the order the runs ask for them. Deletions go
    one at a time: one asked for while another is running or waiting waits
    behind it, and one naming exactly what is already running or waiting is
    not queued again. What the server holds of its running work names the run
    holding the turn and the runs waiting for it, and a waiting run is reported
    as waiting for the holder.
    Across processes there is no queue: of a server's run and a sync or a
    freeze from the command line, whichever comes second is refused at once,
    changing nothing — a server's run as a `conflict` — and goes through when
    it is run again after the other finishes. *(Form: test)*
- **LA-30.** A move's preview (`GET /api/move`) names its pairs in the query,
  `from` and `to` in turn, the n-th `to` the destination of the n-th `from`,
  and changes nothing in the Library or on the device. It answers, out of the
  rename's own plan over the catalog caught up to the head (CK-9): how many
  Entries the set renames; how many of this device's files of them would
  follow their Entries and how many would leave this device, with the bytes
  those that leave come to (EP-10); this device's files in the set that are edited, or
  cannot be read to tell (EP-15); the files under the set this device has that the Library does not
  hold yet — standing in a mapped folder with no Entry at their path, or
  reserved for a Pack (PK-17); and every refusal the move would meet, each a
  `409 refused_move` in the shape every refusal takes, naming its reason: a
  move of some of the same rows still pending (LA-31), the set refused as a
  rename (FM-15, EP-18), an edited file, or an uploading one. A set
  the move would refuse is answered `200` with its refusals; a query naming no
  pair, or more of one side than the other, is refused as `400`, and a locked
  Library as every keyed route refuses it (DK-2). *(Form: test)*
- **LA-31.** A move (`POST /api/move`) names its pairs as its preview does and
  is **background work**: the server accepts it and answers `202` at once —
  before it has its turn at this device's pending work (LA-12), before its
  catch-up, its commit and its relocations — with the number it draws for the
  move (`run`) and the work answer as it stands once the move is accepted.
  Refused there, with nothing accepted, are only a query naming no pair or more
  of one side than the other (`400`), a locked Library as every keyed route
  refuses it (DK-2), and a set touching the rows of a move still pending — a
  path one of its pairs names, a path under one, or a path above one — as a
  `409 refused_move` saying a move of them is under way, rather than queued
  behind it. Accepted moves are carried out one at a time, in the order they
  were accepted, each taking this device's turn at its pending work from its
  catch-up to its last relocation. Under that turn it asks again every refusal
  its preview answers with, and any of them stops the move before anything is
  written: an edited file of this device's in the set, or a file under it the
  Library does not hold yet, would be lost by a file that leaves this device
  (EP-10). So does a set the rename's own plan refuses over the catalog its
  catch-up brought to the head, even where the preview admitted it. Otherwise
  it commits every pair in one Journal record (FM-15, EP-18) and relocates
  this device's files of the renamed Entries (EP-10). The work answer lists
  every move accepted and not yet ended (`moves`), in the order it was
  accepted, each with its `run`, its pairs, and whether it `waits` — behind
  another move, or for the turn while another flow holds it. Every move that
  ends is logged with the server's finished work (LA-12) under the same `run`,
  and leaves the list as it is logged: one whose record committed is `done`,
  saying how many Entries it renamed, how many files followed and how many
  left, and the findings of each — even where this device's files could not
  then be relocated, saying what kept them where they were, which the next
  sync or fetch relocates (EP-10); one that stopped short of the commit —
  refused under its turn, or stopped for any other reason, a locked Library or
  Storage among them — is `stopped`, committed nothing, and carries the refusal
  that stopped it, a refusal of the preview's in the shape the preview shows
  it. While a move is pending, a deletion of rows it touches (in the same
  sense) and a drop onto a folder it names or one under it are refused up
  front as a `409 conflict` saying a move of them is under way, changing
  nothing. A move cannot be stopped (LA-34).
  *(Form: test)*
- **LA-46.** A deletion's preview (`GET /api/delete`) names what it counts the
  way the deletion (`POST /api/delete`) names it — `path` once per folder, which
  takes everything under it, and `entry` once per file — and changes nothing
  in the Library or on the device, arming nothing. It is counted out of this
  device's catalog as it stands, by the deletion's own plan (PK-9), and out of
  nothing else: it catches nothing up and reads no Keyring, so it asks Storage
  nothing, takes no key, and answers while Storage cannot be reached. It
  answers the folders and the files it names, each in Entry Path order; how
  many Entries would leave the Library and the plaintext bytes they come to;
  how many Containers would be removed outright; how many Packs would be
  rebuilt around the Entries they keep (PK-10), with the bytes those rebuilds
  read from Storage — each Pack whole — and the bytes the rebuilt Packs would
  weigh; the named files the Library holds no current Entry at; and whether a
  deletion is already running, behind which this one would wait (LA-12). It
  names no refusal. A Pack whose key is lost (KL-7) is counted as one to be
  rebuilt, since only the Keyring says a key is lost, and it is the deletion,
  reading the Keyring after its own catch-up, that refuses that Pack and names
  it (PK-10, KL-17). Where the Library does not move between the two and every
  Pack the deletion reads back has its key and verifies, the deletion does
  what its preview counted. The preview is refused exactly where the
  deletion is, before anything is counted: a `path` or an `entry` that is not
  an Entry Path as `400`, locked or not (EP-2); a locked Library as every
  keyed route refuses it (DK-2); a query naming no folder and no file, or the
  Library root as a whole, as `400`; a selection touching the rows of a move
  still pending as a `409 conflict` saying a move of them is under way
  (LA-31); and a selection under which the Library holds no current Entry as
  `404`. *(Form: test)*
- **LA-49.** A freeze's preview (`GET /api/freeze`) names its folder by
  `path`, as the freeze (`POST /api/freeze`) does, and counts what that freeze
  would pack, with the freeze's own scan of the files under the folder at
  every depth and the same selection: where runs or drops are still kept for
  the folder, only the files they were asked to pack (PK-17). It counts out of
  this device's catalog as it stands and changes nothing in the Library or on
  the device, arming nothing: it catches nothing up, reads no file's content,
  and asks Storage nothing, so it answers while Storage cannot be reached. It
  answers:
  - `folder` — the folder, as the freeze would name it;
  - `files` and `bytes` — how many files the freeze would pack, and the bytes
    they come to on this device;
  - `in_pack` — how many files under the folder a Pack already holds and
    that have not moved on this device since it last saw them, which the
    freeze leaves alone (PK-1, PK-2), and `changed_in_pack`, how many
    Pack-held files under the folder have moved since then, which it leaves
    to `update` (PK-14); a file is counted in one of the two, not both;
  - `not_here` — how many Entries under the folder this device has no file of
    its own for (EP-10);
  - `receiving` — how many paths under the folder a drop still being
    received, or one cut off part way, has reserved, which no freeze selects
    until that drop has finished receiving (PK-17), and which are counted
    nowhere else;
  - `system_files` and `system_folders` — how many files an operating system
    keeps the scan left out, and how many folders of that kind it left out
    unentered (EP-17);
  - `unavailable` — how many of the mappings the folder lies under this device
    cannot reach right now, under which nothing is counted, not even as not
    here (EP-12);
  - `file_and_folder` — how many of the files it would pack would each make a
    path both a file and a folder, and `in_the_way`, the first five of them in
    Entry Path order, each its `path` and a `message` saying what it would make
    both and what to rename. Where there is any, the freeze is refused whole
    and packs none of `files` (EP-6); the preview names no other refusal;
  - `after_current` — whether a freeze is running, so this one would wait its
    turn, and `already_packing`, whether the freeze under way packs every
    file this one would, or this folder waits its turn already, so the freeze
    would arm no run of its own.

  Where the folder and the catalog do not change between the two, the freeze
  packs what its preview counted. A folder with nothing to pack is answered
  with zero and the counts that say why, not refused. The preview is refused
  exactly where the freeze is, before anything is counted: a `path` that is
  not an Entry Path, and one absent or empty that names the Library root with
  no selection kept for it, as `400 bad_path`; a locked Library as every keyed
  route refuses it (DK-2); and a folder no mapping of this device reaches as
  `409` with the reason `unmapped` (EP-9). *(Form: test)*

### The explorer host

- **LA-13.** The explorer host listens on IPv4 loopback alone (LA-1), and its
  authority is fixed before it answers anything: it binds first, then builds
  what answers around the `127.0.0.1:<port>` it actually bound, and its own
  origin is `http://127.0.0.1:<port>`. It never derives either from a request.
  A request is answered only where its `Host` is that authority exactly, and
  is refused where `Host` is missing, given more than once, or malformed, where
  it names `localhost`, another port or another name, and where the request
  target is in absolute form and names an authority other than that one.
  `Forwarded` and every `X-Forwarded-*` header are ignored: nothing in front of
  the host is trusted to speak for the caller. What this closes is DNS
  rebinding, where a name an attacker controls comes to resolve to loopback
  and a page under that name would otherwise be taken for the host's own.
  *(Form: test for what a request is answered with; prose for the bound
  address being IPv4 loopback, for the reason LA-1 gives.)*
- **LA-14.** Every request under `/api`, a path no route answers included,
  passes one layer of fences, in this order, before anything else is done with
  it — one layer, so that no route can be left outside it:
  1. `Host` is the fixed authority (LA-13), and otherwise the request is
     refused as `403 origin_refused`.
  2. `Origin`, where the request carries one, is the fixed origin exactly; an
     `Origin` of `null`, or one given more than once, is refused the same way.
     `Sec-Fetch-Site`, where the request carries it, is `same-origin`. These
     two fences keep another site's page in the person's own browser out; they
     are not authentication, since a client that is not a browser sets both to
     whatever it likes.
  3. `Authorization` carries `Bearer <browser token>`, given once, and the
     token is one this host issued and still holds (LA-18). A missing,
     duplicated or malformed header and an unknown, expired or revoked token
     are all one answer, `401 authentication_required`, which names none of
     them, and the comparison does not stop at the first byte that differs
     (LA-20).
  4. The token's session is of this host's current generation and Library
     (LA-18). While the Library is locked, only the request that unlocks it
     and the minimal status a page needs to say so pass; every other request
     is answered `423 library_locked`.
  5. Only then is the request forwarded. `Authorization`, `Cookie`, the server
     key's header, `Forwarded` and every `X-Forwarded-*` header the caller
     sent are removed, and the server key and the server's own `Host` are
     attached in their place.

  Until a request has passed all five, the host neither reads the server
  key's file nor opens a connection to the server, so a refused request costs
  the server nothing and learns nothing about it. *(Form: test)*
- **LA-15.** The two credentials never stand in for each other. The host
  never forwards a browser token to the server, and the server never accepts
  one; the host never accepts the server key from a browser as a credential of
  its own. A host that cannot read the server key's file, that finds the
  server stopped, or that finds a server of another run behind its port (LA-4)
  fails closed: it forwards nothing, and it revokes every session it holds,
  rather than reading a newer key on behalf of a token issued while an older
  one stood. Nor does it carry anything of the server's answer that would make
  a credential of it: it follows no redirect, passes no `Set-Cookie` through,
  and emits no `Location` that carries a credential. *(Form: test)*
- **LA-16.** What the host answers without a browser token is a closed list:
  - `/` and the explorer's bundled assets, to a request whose `Host` is the
    fixed authority, with framing by any other page forbidden;
  - `POST /auth/launch`, with the `Host` and `Origin` fences of LA-14 and a
    launch ticket in `Authorization: Launch <ticket>`, which answers a new
    browser token, how many seconds it is valid for as `expires_in`, and the
    host's `instance_id` (LA-18). Its body is JSON: a body that is not JSON is
    `400`, and a request whose `Content-Type` is not JSON is `415`;
  - `GET /auth/session`, with a browser token, which answers when its session
    expires, whether the Library is locked or unlocked, and, while it is
    locked, why where that is known (DK-4), and nothing else;
  - `POST /auth/session/revoke`, with a browser token, which revokes that
    token's own session and no other.

  `/auth` and everything under it is the host's own and is never forwarded,
  and a path under it that is not on this list is a fixed `404`. The host
  answers no cross-origin request: it sends no `Access-Control-Allow-*`
  header, and an `OPTIONS` request is refused like any other method a route
  does not take. *(Form: test)*
- **LA-17.** A launch ticket is issued only by a call within the host's own
  process — the desktop app's, as it loads the explorer into a window of its
  own, or the development host's, as it writes a launch file (LA-21) — and by
  no HTTP request whatever. It is good for one exchange, and it expires 60
  seconds after it was issued. At most 4 tickets are live at once, and issuing
  a fifth expires the oldest one not yet exchanged. Of concurrent exchanges of one
  ticket, exactly one succeeds. A ticket that was exchanged, expired, never
  issued, or issued before the host's generation changed is refused as one
  answer, `401`, that names none of these. Exchanges are limited across the
  whole host, not per caller, to 10 a second with a burst of 20, and past that
  are answered `429` with a `Retry-After` saying when the next is let through.
  *(Form: test for what an exchange is answered with; prose for no HTTP
  request reaching the issuing call, which is honored by construction: the
  call is on a handle no request handler is given.)*
- **LA-18.** A browser token stands for one **session**, of one Library and
  one generation of the host: the run of the host and the server behind it
  during which neither restarted and the Library served did not change. The
  host draws an `instance_id` for each generation and hands it to the page with
  every token, so that a page can tell one generation from the next; it is
  public, and admits nothing. At most 8 sessions are held at once, and an
  exchange that would make a ninth is not refused: the host revokes the
  session whose token was used least recently — used meaning authenticated
  by any request, `/auth/session` included, or else issued — and admits the
  new one. A cap that refused would refuse the owner, since closing the
  explorer's page ends no session; one that evicts is safe, since an exchange
  needs a ticket, which only the owner's account can come by (LA-17, LA-21).
  The eviction is recorded as an event by its kind, a fixed reason and a count
  alone (EL-1).
  A session expires 12 hours after its token was issued, and is never
  extended: nothing refreshes a token or moves its expiry. A session is
  renewed only by a new one — a new token, from the exchange of a new ticket,
  which only the process the host runs in can give (LA-17). The desktop app
  gives its explorer window one on its own, ahead of the expiry: it issues a
  fresh ticket on a timer of its own and hands it to the page one way, and no
  page has a call that makes it issue one. The page exchanges it, holds the
  new token in place of the old for every request from then on, and keeps it
  where it kept the old, without loading again, so that what it shows stays;
  it then revokes the old session with the old token, so that one window does
  not fill the cap. A token of another generation is no renewal, and ends the
  page's session. A page whose session ended exchanges a new ticket too, which
  reaches it as LA-21 says. Every ticket and token is
  discarded when the host or the server restarts and when the Library it
  serves changes; a Library that locks keeps its sessions, which are then
  refused data (LA-14). A session is revoked singly by a request carrying its
  own token (LA-16) — which the explorer offers no control to make — and all
  of them at once when the process the host runs in quits or retires its
  credentials, which spends every ticket not yet exchanged as well, so that no
  ticket makes a session after every session was revoked. *(Form: test)*
- **LA-19.** What the host reads of a request is bounded before it is read. A
  request to `/auth` brings at most 1 KiB of body, any request at most 8 KiB
  of headers. Reading any request's head and reading the body of a request to
  `/auth` are given 5 seconds each, the body's counted from when its reading
  began rather than from the start of the request.
  A request carrying a large body — an upload — that is refused by LA-14 is
  refused without its body being read, and the connection it came on is
  closed rather than drained. *(Form: test)*
- **LA-20.** A launch ticket and a browser token are each 32 bytes from the
  operating system's CSPRNG, written as unpadded base64url — 43 characters —
  and anything presented as either is checked for that length and alphabet
  before it is looked up. The host holds each only as its SHA-256 digest, and
  holds those digests in memory alone: never on disk, and never as an
  identifier in an event (EL-1). A presented credential's digest is compared
  against those held without stopping at the first byte that differs.
  *(Form: test for the encoding and its validation; prose for the rest — that
  no copy reaches a disk or an event is an absence claim, and the comparison's
  timing is what no test over the verdict observes, as with LA-7; both are
  honored by construction: the secret lives in a type that overwrites its
  bytes when dropped and renders as redacted, and only its digest is kept.)*
- **LA-21.** A ticket reaches the explorer's page in the fragment of the URL
  the page is loaded from, `http://127.0.0.1:<port>/#launch=<ticket>`, and is
  put nowhere another account on the device can read. The desktop app loads
  its own window from that URL itself: the URL goes from the app's process to
  the window's renderer and onto no command line, into no file and into no
  log. A window whose page has lost its session — the server restarted, the
  Library served changed, or the exchange of a ticket handed over to renew it
  (LA-18) was refused — is loaded again from a fresh ticket by the app on its
  own: the page tells the app, one way and with no answer, that it holds no
  session, and the app loads the window afresh as *Reload the explorer* does.
  Only the explorer's own window, from the explorer's origin, is heard saying
  so, as only it may hand a drop over (LA-26); anything else saying it is let
  be, with a warning. The app loads the window afresh only where it can use
  a ticket: not while no Library is served or the app is quitting; while the
  Library is locked, it waits for the Library to be unlocked before loading
  the window; and not again within a
  minute of the last time, so that a page that cannot hold a session is not
  loaded round and round. The desktop app writes no file
  for a ticket and hands none to a browser. Only the development host — the
  host a checkout runs in front of a server already running, to serve the
  explorer's build to a system browser — writes a file. A browser is started
  with its URL on its command line, which another account on the device can
  read, so the ticket reaches it through a launch file only the account that
  owns the Library can read. The host writes an HTML page that refreshes to
  the URL above into a directory of mode `0700`, as a file of mode `0600`
  created exclusively under a temporary name and renamed into place, and a
  person opens that file's `file:` URL in the browser — so a command line
  carries a path and never a ticket. The file is removed once its ticket is
  exchanged or has expired, and a file that could not be removed leaves a
  ticket that is still spent (LA-17). Either way, the page takes the ticket
  out of the fragment, removes it from the address with `history.replaceState`
  before it does anything else, and exchanges it (LA-16). A page that holds no
  token reads no Library data, and says to reload the explorer from the app or
  to open the launch file: in a browser, where nothing loads it afresh, that
  is the page a person sees. *(Form: test for the modes, the exclusive
  creation, the page's handling of the fragment, and the page telling the
  desktop app it holds no session, the app hearing it from the explorer's own
  window and origin alone, and the app loading the window afresh where it
  can; prose for the window's URL staying within the app and the browser's
  command line carrying no ticket, which are properties of how the app loads
  its window and of how the development host's file is opened, honored by
  construction.)*

### The Passphrase door

- **LA-22.** The desktop app takes a Passphrase through a door of its own: a
  listener on IPv4 loopback alone, bound before it answers, whose authority
  and origin are fixed from the address it bound as the explorer host's are
  (LA-13). It serves the Passphrase page itself, and the page submits to the
  origin it was served from, so the Passphrase goes from the window to the
  process that unlocks the Library without passing through the shell's own
  process, and no cross-origin request is made or answered: the door sends no
  `Access-Control-Allow-*` header, and an `OPTIONS` request is refused like
  any other method a route does not take. Every path is answered only where
  `Host` is the fixed authority exactly, and refused as `403` where it is
  missing, given more than once, or anything else, and every request brings
  at most 8 KiB of headers, as one to the explorer host does (LA-19),
  refused as `431`. A submission (`POST /submit`) passes, in this order:
  `Origin` given once and equal to the door's own origin, and `Sec-Fetch-Site`
  given once as `same-origin` — both required, since the one client the door
  answers is the app's own window, which sends both — refused as `403`; a
  window's token (LA-23), refused as `401`; a JSON body, refused as `415`
  where `Content-Type` does not say JSON and `400` where it is not a
  submission; and at most 4 KiB of body arriving within 5 seconds, refused as
  `413` — before a byte of it is read where it says it is longer, and where it
  passes the bound otherwise — and as `408` where it takes longer. A look at
  what the window is for (`GET /window`) passes the same `Host`,
  `Sec-Fetch-Site` and token fences, and `Origin` only where one is given,
  which a same-origin `GET` does not send. A refused open or unlock is
  answered with one sentence that names no path. A join (LA-50) is submitted
  (`POST /join`) past the same fences in the same order; what its window then
  tells it (`POST /join/consent`, `/join/acknowledge` and `/join/cancel`,
  which take no body) passes them up to the token, and asking where it stands
  (`GET /join`) is a look.
  *(Form: test)*
- **LA-23.** The door admits a window by a **door token**: one per opening of
  the window, 32 bytes from the operating system's CSPRNG written as unpadded
  base64url, the secret type the explorer host's tickets are (LA-20), held by
  the door only as its digest and compared without stopping at the first byte
  that differs. It reaches the window in the fragment of the URL the app loads
  the window from, `http://127.0.0.1:<port>/#door=<token>`, and the page takes
  it out of the address with `history.replaceState` before it does anything
  else, presenting it as `Authorization: Door <token>`. A token is bound to
  the mode the window was opened in — opening a Library, or unlocking the one
  served in place — which the door holds beside it rather than taking from
  anything the window sends. Each window's token is its own: at most 4 are
  held at once, and opening a fifth window ends the oldest token. Every token
  ends when the app retires its credentials, as it quits and when the server
  stops (LA-18). A missing, unknown, malformed or ended token is one answer,
  `401`, which names none of these and says the window has to be opened
  again. *(Form: test for the token's encoding, its independence and its
  ending; prose for the comparison's timing and the digest being all that is
  held, for the reasons LA-20 gives.)*
- **LA-24.** A token ends when its window's submission opens or unlocks the
  Library — a join's (LA-50) once the Library it joined is open — and after 5
  refused submissions. Every submission refused once its
  token was admitted counts — a body over its bound or not a submission, a
  Passphrase that does not open the Library, another Library already open, a
  join refused before it begins — and none refused before its token is looked
  at does, nor does a join that was begun and then refused or cancelled. The answer to a
  refusal says whether the token has ended with it; once it has, the window
  says it has to be opened again from the app, and the app is told that a
  window's token ended unused, so that it loads that window afresh, from a
  token of its own, the next time it brings it forward. Submissions are taken
  one at a time across every window: of two at once, the second is taken once
  the first has its answer, and sees what the first did — the Library the
  first opened is answered as open, and another is refused. *(Form: test)*
- **LA-25.** No event the door records carries a door token, its digest, the
  door's URL or its address (EL-1): a window's token being issued, a
  submission refused, and a token ending are recorded by their kind, a fixed
  reason and the counts they left. Nor does anything the app tells its shell
  carry one: the shell is told what happened — a Library opened or unlocked,
  an unlock asked for, a window's token ended unused, a consent waited for, the
  server stopped — by its kind alone, and asks for a URL or a ticket through a
  call of its own. *(Form: test)*
- **LA-50.** A window opened to open a Library on a device that holds none is
  given a form that **joins** one kept in Google Drive instead, and on a device
  that holds one, whole and readable or not, the ordinary form and nothing
  else. The form asks for an OAuth client ID, the client secret where the client
  has one, the Recovery Code, and a new Passphrase for this device, twice. The
  Library is the one the Recovery Code opens among those the account holds
  (FM-18), so its folder is not asked for. It may be given all the same, as its
  address, `https://drive.google.com/drive/folders/<id>`, with `u/<n>/` before
  `folders` and a query or a fragment after the ID where the browser put them, or
  as the ID alone; the account's folders are then not listed.
  - What can be refused without asking anybody is refused as the submission is
    taken: a folder given as neither, no client ID, a Recovery Code that is
    missing or longer than any is (DK-10), a Passphrase that is empty or typed
    two ways, a Library already on the device, and a join already under way.
    Whether the Recovery Code is one (KD-11) is the join's own first question,
    asked before a consent is.
  - A submission that is taken is answered at once, and the window asks where
    the join stands: being joined, waiting for the consent, having something to
    tell the person before the Library is opened, opening it, ended, or refused.
    A refusal is one sentence that names no path and no folder and repeats
    nothing that was entered. That no Library of the account opens with the
    Recovery Code, that the account shows the client no Library at all, that a
    Library there could not be read, and that the Library in the folder given
    does not open with the code each have a sentence of their own.
  - Once the join has ended, the Library is opened with the Passphrase just
    chosen, along the path an ordinary submission takes, and nobody is asked for
    it again. Where the folder holds nothing of the Library yet, the person is
    told so first; they are told likewise where the Library's name could not be
    read from what the folder holds, and, if the Recovery Code did not open the
    Keyring there either, that the code may be another Library's. A code the
    Keyring shows to be another Library's is refused instead (FM-18). Where the Library was joined and does not
    open, the window says so and shows the ordinary form, which now lists it.
  - One join is under way at a time, on the device and not in the window alone: a
    join holds an exclusive advisory lock of the operating system's while it
    builds, `coffret join` as much as the app's, and one started meanwhile is
    refused before it reads a secret or touches anything of the first, saying
    that another is running and to wait for it or end it. The lock goes however
    its holder ends. One that is cancelled from its window, refused, or left
    waiting until the consent's own time runs out leaves nothing of it on the
    device — no Library, no account, nothing half built — and so does one whose
    window closes or whose app quits; the next one starts from nothing. Once the
    join has put its Library on the device, the Library stays: a join cancelled
    after that and before it opens the Library leaves it unopened, for the
    ordinary form. A window loaded afresh while the join goes on is told where it
    stands.
  *(Form: test)*
- **LA-51.** The consent page a join waits on is opened in the system browser by
  the app's shell, never in a window of the app's. The shell is told that a
  consent is waited for by the kind of the event alone (LA-25), asks for the
  page's URL through a call of its own, which answers only while the consent is
  waited for, and opens nothing that is not `https`. The window is never given
  the URL: it asks for the page to be opened again, and the shell is told again.
  No event the app records carries the URL, the Recovery Code, the Passphrase or
  the client secret (EL-1). *(Form: test)*

### The import

- **LA-26.** The desktop app takes a drop onto the explorer's window by the
  paths of what was let go of, and holds the regular files it took under a
  **drop handle**: 32 bytes from the operating system's CSPRNG, written as
  lowercase hex. A drop is held for 10 minutes; at most 4 are held at once,
  and holding a fifth ends the oldest. A handle is used once: the import that
  names it takes the drop, whatever that request then comes to, and the drop
  is held no longer. An import refused before its handle is read — the
  Library locked (DK-2), or a body this route does not read (LA-27) — takes
  nothing, and the drop stays held. An import naming a handle that was never
  drawn, was used, was ended by a later drop or has expired is refused as a
  whole as `400`, before anything is read, with one sentence that names none
  of these.
  What the page is told of a drop is the handle and, per file taken, its path
  relative to the folder the dropped item stood in, its size and its
  modification time, beside what was not taken and why — never a path on the
  device. What the walk left out because an operating system keeps it (EP-17)
  travels in the same list as what was not taken, under a reason of its own —
  `system_file` or `system_folder`, by what stood there — and the page says it
  apart, in a quiet line of its own and never as something not taken. Only the
  explorer's own window may hand a drop over, from the explorer's origin, as a
  list of the items' paths. No event records a handle, a path on the device or a
  dropped file's name (EL-1): walking, holding and taking a drop, and
  importing it, are recorded by counts and refusal kinds. *(Form: test)*
  - The files and folders picked with the explorer's + are one drop onto the
    explorer, taken exactly as a drop is, so every rule that says "a drop"
    says it of a pick too. In the desktop app they are held by their paths
    under one handle as this rule holds a drop: a file picked on its own stands
    as that file, and a folder picked whole stands as that folder, walked as a
    dropped folder is (LA-29) rather than as the files the picker listed in
    it. In a browser they are walked on the page as a browser's drop is,
    against the same list of the files an operating system keeps (EP-17), a
    folder picked whole standing as that folder there too, and sent as one
    upload.
- **LA-27.** An import (`POST /api/import`) is a JSON body naming the folder of
  the Library, whether the drop goes in as a Pack (PK-17), the handle, and per
  file its index in the held set and the name it is to have relative to the
  folder. No path on the device is accepted over HTTP: a body carrying any
  other field is refused as a whole as `400`, a name is an Entry Path relative
  to the folder or that file is refused as one (EP-2), and an index outside the
  held set refuses the request as a whole as `400` before anything lands. The
  request passes the same fences every route does (LA-2, LA-5), and is answered
  in the upload's shape: what was written, and each file refused with its
  refusal. *(Form: test)*
- **LA-28.** An import is bounded by three things and not by LA-9's budgets,
  which are about what one socket carries: the room the volume a file lands on
  has for what is still coming, asked of each file before it is taken as LA-11
  asks it of an upload's part, what is still coming being the lengths the walk
  stated less what has been taken; at most as many files per request as LA-9
  allows an upload parts — 65,536, which guards against a request naming
  countless tiny files, as the count does an upload, while the room carries
  the rest — refused as LA-10 refuses an upload past it; and the held set,
  which no request adds to. The body is read with room for a long name for
  each file it may name, so that the count, and not the length of the names,
  is what refuses an import. A file is held to the length the walk
  stated: one that grew since it was dropped is refused part way through, as a
  `conflict`, and leaves neither a file under its final name nor its scratch
  (EP-11). *(Form: test)*
- **LA-29.** The walk of a drop — a pick with the explorer's + included
  (LA-26) — follows no symbolic link and takes none: a link
  to a file and a link to a folder are each reported as neither, as is anything
  else that is not a regular file or a folder, and nothing under a linked
  folder is walked (EP-8). A dropped folder is walked depth first, its children
  in the byte order of their names; an empty folder contributes nothing. A name
  coffret keeps for itself inside a mapped folder — the scratch prefix and the
  management area, in the one rule a scan and an upload read them by (EP-11,
  EP-14) — is reported as refused and not walked. A name an operating system
  keeps beside the person's own (EP-17) — at any depth, the dropped item
  itself included, and a volume's own folders directly in a dropped folder — is
  left out and not walked, and reported apart from what was refused. An empty
  path, a path that is not there, a name that is not text (EP-1), and one the
  operating system will not read are reported, not left out. The import reads
  each file again from the folder its dropped item stood in, descending without
  following a link, so a file replaced by a link since it was dropped is refused
  rather than followed. *(Form: test)*

### Reading on

- **LA-32.** The server answers, for one row of the Library — a file or a
  folder, named by its Entry Path — the file before it and the file after it
  in **reading order**
  (`GET /api/beside?path=<row>[&folder=true][&under=<folder>]`), each
  `null` at that end of the Library. Reading order is the order the explorer's
  tree draws the whole Library in with every folder open: depth first, and in
  each folder its folders before its files, each in EP-3 order, so the file
  after the last file of one folder is the first file of the next, at any
  depth. A folder takes no place of its own: its place is just before
  everything under it. Only the catalog's current Entries are in the order —
  a file standing in a mapped folder that no run has carried in is not — and
  the answer is the catalog's alone: it reads nothing of Storage, so it
  answers for folders nobody has listed, and it arms nothing. A row the
  Library holds nothing at is answered for the place its path names; a path
  that is not one is refused as `400` (EP-2). Asked with `&under=<folder>`,
  the answer is limited to the files standing under that folder, at any
  depth: the nearest of them either side of the row, wherever the row
  stands, each `null` where none of them stands that way. The file at the
  folder's own path is beside the folder, not under it, and stands after
  everything under it, so asked about, it answers with the folder's last
  file as `previous`. An empty `under` is the Library root, the same as
  none; one that is not a path is refused as `400` (EP-2). This is how a
  tree a filter keeps (LA-40 to LA-42) reads on inside the folders it kept.
  *(Form: test)*
- **LA-48.** What the server reads of the Index to read on and to read a file
  does not grow with the Library, nor with the folders the reader passes,
  beyond what each read touches; no read covers the Entries, the
  materialization records or the Containers of the Library or of a subtree:
  - the files beside a row (`GET /api/beside`, LA-32) are found from the
    folder the row stands in up towards `under` or the root, by the nearest
    child folder or Entry of each folder on the side looked at, and then down
    the first or last child of each folder into the file answered: each a
    lookup by the folder it stands directly in, ended by the first row on
    that side, so a few rows for each level of the path;
  - whether a file read from this device's disk stands in a folder not wholly
    here, which is whether its read arms that folder's fill (LA-33), is a test
    for the existence of one remote Entry (EP-10) standing directly in the
    folder, ended by the first found;
  - the Container a fetch reads an Entry from, and the parcels this device
    holds of it (PK-21), are looked up by that Container's ID. Letting go of
    held parcels whose Container has left the current set reads every parcel
    this device holds and then only their Containers, by ID: what this device
    holds, not what the Library does.

  *(Form: test for the files beside a row, the test for a folder not wholly
  here, the lookup of Containers by ID and the parcels held of one Container;
  prose for the reading of every held parcel, which is bounded by what this
  device holds, honored by construction.)*
- **LA-33.** A file may be read without arming the fill of its folder: the
  **read ahead** (`GET /api/file?path=<entry>&fill=false`). It is answered as
  a read is, from the file on this device or, where there is none, by the
  fetch that places it (EP-11), and it arms no fill — neither the one a fetch
  arms nor the one a page answered from disk in a folder not wholly here arms
  — so the fill running when it lands goes on running and nothing waits
  behind it, and none is recorded for it. The parcels its fetch reads are held
  as any fetch's are (PK-19, PK-21), so a later fill or read of the same pages
  asks Storage for nothing more of them. A file in a folder this device has
  not mapped is refused as a read of it is (EP-9). What its fetch read of the
  committed Keyring (KL-15) and the kept parcels it found not held (PK-21),
  which a fill's fetch would have said in that fill's findings, are said in
  the work answer's own `findings`, beside the runs, rather than handed to a
  fill that may never follow: each numbered and stamped with when it was
  heard, newest first, each said once in the process however many reads find
  it, the oldest dropped past a fixed count, and gone with the process as the
  log is (LA-12). Its refusal is not logged (LA-12). A read that would arm a
  fill but whose fetch finds its file already placed, or whose Entry is
  declined, arms none; what that fetch carried of the committed Keyring (KL-15) and
  the kept parcels it found not held (PK-21) is said in the work answer's own
  `findings`, as a read ahead's is, and a declined Entry's refusal keeps its
  one shape, carrying none of it. The explorer reads ahead
  for the first pages of the folder its reader is about to read on into, and
  for the cover of a folder its reader's sheet or its details pane is on
  where this device does not have it, so that walking past a folder fetches
  one image and sets none of it coming. A peek (`&peek=true`), which the
  details pane asks for a file's own picture, never fetches. *(Form: test)*

### Stopping work

- **LA-34.** An **add** is one drop or one **+**: the files one upload or one
  import (LA-26) writes into a mapped folder, and the run that carries them
  into the Library — a sync, or a freeze where the person chose a Pack
  (PK-17). The server holds every add it is carrying in, beside the rest of
  its work (LA-12), and a run holds the adds it carries. An add, a freeze and
  a fill pass through these **run states**, and a person can stop one in
  either of the first two:
  1. **queued** — armed, and waiting for a worker or for this device's turn
     at its pending work (LA-12), or, a book or a folder, waiting in its
     flow's queue behind the run on record; an add is queued from its first
     file to the moment its run takes it up, and **receiving** while its
     request is still taking files;
  2. **running** — its flow under way, before its commit;
  3. **committing** — from the moment its flow says it is committing
     (CP-1): a sync's and a freeze's commit phase, and every phase after it;
     a fill commits nothing, so it is never in this state;
  4. **ended** — with a **result**: `done`, `stopped` (it failed, and says
     what stopped it, LA-12), or `cancelled` (a person stopped it, LA-35).

  The result is a separate question from whether the run's batch
  **committed**: a run that failed after its commit landed committed all the
  same (CP-1), and one cancelled never did. A deletion and a move can be
  stopped in no state: neither offers a Stop. The work answer says, of each
  running sync, freeze and fill, whether its line offers a Stop (`stop`):
  `offered`, `asked` once one was pressed and not yet answered, `committing`
  once it has begun committing, and `null` otherwise — a sync carrying no add
  offers none, since a sync is stopped only through its adds. Every book and
  folder its freeze's or fill's queue lists as waiting offers a Stop, save a
  book already asked, which the freeze lists as stopping. It lists the
  adds the server holds — each until its run has ended, or, stopped, until it
  has been undone — and whether each was asked to stop. *(Form: test)*
- **LA-35.** A stop (`POST /api/stop`) is keyed like every route (LA-2),
  refused while the Library is locked as every keyed route is (DK-2), and
  names what it stops: an add, by the name the page gave it in its request
  (`?add=` on an upload, `add` on an import) or one the server drew; the
  sync, freeze, or fill on record, by its run number; or a book or a folder
  waiting in its flow's queue, by its folder as a listing spells it. An add's
  name is one to sixty-four ASCII letters, digits, `-` or `_`; a request
  naming one otherwise is refused as a bad request, and one naming an add
  already under way by that name is refused as a conflict; an add with no
  name is given one by the server. Stopping a sync is stopping every add it carries, and stopping a
  freeze stops every add whose files it packs. A book or a folder stopped in
  its queue, holding no add, leaves it at once and is logged `cancelled`
  (LA-12); a book holding adds is stopped through them: it stays queued,
  listed as stopping, until the run that takes it up undoes each (LA-36)
  before it reads anything, nothing else of the book packed, and it is
  logged as LA-12 says. A stop is a request: it is answered at once, `202`, with
  the work answer, which says the run was asked — or `409` with nothing
  asked, where an add it names could not be undone (LA-36); the run
  answers it by ending. A run asked before it begins committing ends `cancelled`, having
  committed nothing; one that has begun committing takes no stop, and one
  asked all the same — or asked at the moment it began committing — ends with
  its real result, `done` or `stopped`, never `cancelled`, because a batch
  that may have landed must not be reported as cancelled (PK-7). The stage a
  stop is decided by is read under the one lock the run's steps are written
  under, so a run is never both committing and cancelled. A stop naming
  nothing under way, or a run that is no longer the one on record, changes
  nothing. An add stopped while receiving is answered by its own request,
  before its next file or between two pieces of one, `cancelled` with nothing
  in `written`; one queued is answered by its run as that run is taken up,
  before it reads anything. A stop whose answer the page never reads — the
  page reloaded — is still answered: the add is listed as stopping, and then
  the log says what the stop came to (LA-12, LA-36). A run, an add, or a
  book or folder stopped in its queue that ended `cancelled` offers no Retry:
  what a person stopped is asked for again the way it was asked the first
  time. *(Form: test)*
- **LA-36.** Stopping an add **undoes** it on this device. Every file the add
  wrote into the folder is taken away, and nothing else: one written where
  nothing stood is removed, and one written over a file that stood at its
  path is replaced by that file again — never another file put in its place
  since it landed, never the file an import was made from, and never a file a
  run committed meanwhile, which is the Library's. Before an add writes over
  a file, it keeps that file aside by a second link to it under a scratch
  name in the same folder (OC-8), and it lets that link go when it ends,
  however it ends. Where the folder's filesystem makes no hard link, the file
  cannot be put back, so a stop of that add — or of a run carrying it — is
  refused, naming the file and saying it cannot be put back, and the add goes
  on to its run; a stop asked before such a file is written over keeps it
  from being written over at all. The folders the add made on the way are
  removed where it left them empty, and the
  reservation its drop made for its Pack (PK-17) is released; one it took
  over from a drop cut off before it is kept, for the files that drop
  received. The undo is made by the flow that carries the add, under its turn
  at this device's pending work and before that flow scans again — or, for a
  Pack drop still receiving, by its own request, whose live reservation keeps
  every run off its files (PK-17) — so no run carries in a file being
  removed. A run a stop cut short is an interrupted run, which the next run
  settles (OC-2, OC-3), and what it sent to Storage without committing is
  left to the cleanup of orphaned objects (OC-2). The adds a stopped run
  carried that nobody stopped are armed again, and so is a folder somebody
  asked to have packed, or one still owed a pack, that joined their book,
  unless the stop was of the run itself or of its book in its queue; a book
  that was only adds, every one of them stopped, is not armed again. A folder
  asked for after a run of it was asked to stop waits its own turn. The log keeps one entry per
  stopped add (LA-12), saying how many files it had written, how many were
  taken away, how many a run had committed, and how many are still in the
  folder; it offers no second attempt, since adding again is dropping again.
  A file of the add's still in the folder — one this device would not remove
  or put the earlier file back over — is one like any copied there, which a
  sync whose scope covers it carries in — a full sync, or a later drop into
  that folder, since the sync a drop arms walks only the folders that drop
  wrote into (EP-10) — unless the person takes it away first.
  An add every file of which a run had committed is not logged as stopped:
  that run's own entry answers the stop. *(Form: test)*
- **LA-37.** A fill a person stops stops where a fill superseded by another
  folder does: between two parcels, and between two Entries (PK-21). What it
  placed stays, each file whole and recorded (EP-10), and nothing is left
  half-written at a path (EP-11); the parcels it read stay held. A reader's
  own fetch of one file is stopped by the page withdrawing its request: a
  fetch already under way is carried to its end — the file placed whole and
  recorded, every parcel it reads read to its end (PK-21) — one still
  waiting its turn is never begun, and no fill is armed by it. *(Form: test for the fill; prose for the
  reader's fetch, which is the page withdrawing a request this server answers
  as any other.)*

### The explorer's own state

- **LA-38.** Which set of colours this device's explorer is drawn in —
  `system`, the one the browser reports the system as asking for, followed as
  it changes; `light`; or `dark` — is this device's own state, kept by the
  server in a file of the state directory beside the Libraries and not in any
  Library, so it is the same whichever Library the device opens and nothing of
  it is ever uploaded. The server answers it (`GET /api/appearance`, as
  `{"appearance": …}`) and keeps a new one (`POST /api/appearance` with the
  same body, answered as the `GET` is). A device that never chose, or whose
  file cannot be read, is answered `system`; a body naming anything but the
  three is refused as `400` and leaves the kept choice as it was. It needs no
  key, so a locked server answers both, and neither records anybody being
  here (DK-4); the explorer host's fence (LA-14) still refuses them while
  the Library is locked, as it does every request but the unlock and the
  minimal status. It is kept by the server rather than in the page's storage
  because the desktop app serves the explorer on a port chosen at each launch
  (LA-13), so the page's origin, and the storage the browser keys by it, is new
  at every launch. The explorer host serves the explorer's page in the set
  kept, read as it serves the page: `light` or `dark` is written into the page
  itself — its `<meta name="color-scheme">` and its root element — so the
  page's first frame is drawn in that set before `GET /api/appearance` is
  answered, and `system` serves the page as it was built. In the desktop
  app's window, the page tells the app, once the server has taken a new
  choice, that it changed, saying nothing of which, and only the explorer's
  own page, from the origin it is served from, is heard; the app reads the
  kept choice afresh and draws its windows' native chrome in it, following
  the system for `system` and where it cannot be read.
  *(Form: test)*
- **LA-43.** What this device's explorer last had its tree filtered by — the
  name typed in its search field, whether the most recent books (LA-41) are
  asked for, and how many — is this device's own state too, kept by the
  server in the same file as the appearance (LA-38) and for the same reason:
  never in a Library, so nothing of it is ever uploaded, and not in the page's
  storage, which the desktop app's next launch does not have. Keeping either
  leaves the other as it was, and a file kept before the filter was (the
  appearance alone) reads with no filter. The server answers it
  (`GET /api/filter-settings`, as
  `{"name": …, "recentOn": …, "recent": …}`, the name as typed) and keeps new
  settings (`POST /api/filter-settings` with the same body, answered as the
  `GET` is). A device that never kept any, or whose kept settings cannot be
  read, is answered no filter: an empty name, `recentOn` false and `recent`
  10, the count the explorer offers at first. A body whose `recent` is not a
  whole number from 1 to 4,294,967,295, whose name is longer than 1,000
  characters, or which lacks a field or carries one more, is refused as `400`
  and leaves what was kept as it was. A name's characters are its Unicode
  scalar values, so a character outside the Basic Multilingual Plane, as most
  emoji are, is one and not the two UTF-16 units a browser counts it as.
  Unlike the appearance, both are refused by the server itself while the
  Library is locked, as every route that reads the catalog is (DK-2),
  although neither needs its key: a name typed to filter the tree says
  something about what the Library holds, so a locked server neither hands it
  out nor takes a new one. Needing no key, neither
  records anybody being here (DK-4).
  The explorer reads the kept settings as it opens and applies them before it
  first draws a filtered tree, so it opens filtered as it was left, and keeps
  each change: a change of Recent or its count at once, and the name once
  typing in it pauses or the field is left, not at every key. It stops the
  name at the 1,000 characters the server keeps, counted as the server counts
  them, wherever the name is typed or pasted: what goes past them is not
  entered, so the explorer never asks to keep a name the server refuses. A
  change it
  could not keep, or kept settings it could not read, is said in the page's
  console and leaves the filter on screen as it is. A change made on the page
  before the kept settings are answered wins over them: the answer that
  arrives after it is not applied.
  Kept settings that read the same as the ones on screen — no filter, on a
  device that never kept any — are left as they stand, so nothing drawn from
  them is drawn again. Once a locked Library is unlocked, the explorer reads
  the kept settings again where it has neither read them nor had a change
  made, and keeps the settings on screen again where the last change it sent
  was refused.
  *(Form: test)*

### The folders of the Library

- **LA-44.** The server answers what one folder of the Library holds, one
  level down (`GET /api/list?path=…`, the Library root where the path is
  absent or empty), out of the Index, this device's mappings and the mapped
  folder on its disk, and nothing of Storage. A folder is what the
  separators of the Entry Paths under it imply (EP-2), so the answer carries:
  - `path` — the folder asked about, the empty string for the root;
  - `folders` — each folder standing directly in it, in EP-3 order, named by
    its last component and its whole path, with `mapped` as below; how many
    current Entries stand at every depth below it (`files_total`) and how many
    of them are present on this device (`files_present`, EP-10);
    `present_throughout`, whether every one of them is; `size`, the plaintext
    bytes of all of them, here or not; and `mtime`, the newest modification
    time among them, in UTC, and `null` where that time is a count of seconds
    no calendar reaches;
  - `files` — each current Entry standing directly in it, named by its last
    component and its whole path, with its size, its `mtime` and its deposit
    time (`deposited_at`, FM-15), each in UTC and `null` where it is a count
    of seconds no calendar reaches, whether this device has it (`present` or
    `remote`, EP-10) and the kind of Container it lives in (`container`,
    PK-15), merged in EP-3 order with the files standing in the mapped folder
    that the Library holds no Entry for (`added`, with the local file's size
    and `mtime`, and `null` for its deposit time and its Container, since no
    Entry holds it and nothing of it has been deposited). Every row also says
    whether a reservation of a drop that asks for a Pack names its path
    (`reserved`, PK-17), and whether a browser can draw it and as which media
    type, by its extension (`openable`, `content_type`). An Entry standing at
    exactly the folder's own path is not a child of it and is not among them;
  - `folders_on_disk` — the names of the folders standing in the mapped
    folder that are not folders of the Library, in EP-3 order; coffret's
    scratch, the management area (EP-14) and symbolic links are never named;
  - `mapped` — whether a mapping of this device reaches the folder (EP-9): the
    root by a root mapping alone, any other folder by the mapping of its
    top-level component or the root mapping;
  - `held` — whether the Library has the folder at all: `true` where a current
    Entry stands under it, and always for the root, which is the Library rather
    than a path; a folder the Library does not have is answered with empty
    lists and `false`, not refused;
  - `empty_mapped_prefixes` — at the root only, the top-level folders this
    device maps that no current Entry stands under yet, in EP-3 order.
  *(Form: test)*
- **LA-47.** The server answers every folder of the Library
  (`GET /api/folders`, as `{"folders": […]}`), out of the Index and nothing of
  Storage: flat, each folder named by its whole path, in EP-3 order. A folder
  is what the separators of the Entry Paths under it imply (EP-2), so the
  answer holds exactly the folders a current Entry stands under at any depth,
  every ancestor of a deep path among them, and never the Library root, which
  is no path; a Library holding no Entry, or only Entries at its root, is
  answered with none. Nesting them into a tree is the explorer's. It is keyed
  like every route (LA-2), refused while the Library is locked, as every route
  that reads the catalog is (DK-2), and changes nothing. *(Form: test)*

- **LA-45.** What the server reads of the Index to answer a folder's listing
  (`GET /api/list`, LA-44), what the whole Library comes to
  (`GET /api/library/totals`, LA-39) and every folder of the Library
  (`GET /api/folders`, LA-47) does not grow with the Entries below the folder
  beyond what the answer itself holds: each row it answers with is found by key, at
  a cost of the rows answered times the logarithm of the Entries the Library
  holds, and no read covers the Entries, the materialization records or the
  Containers of a subtree. What a folder's child folders and the Library come
  to is kept for each folder beside the catalog, on this device alone — no
  Index Snapshot carries it and nothing of it reaches Storage (CK-7) — and is
  brought up to date by every write of the Entries or of the materialization
  records, in the same transaction. Two reads beside these are not by key, and a
  folder's listing makes both. It reads every mapping this device holds, to
  say which rows are `mapped` and to find the folder on disk: at most one for
  the Library root and one for each top-level component (EP-9), so they do
  not grow with the Entries. And it reads every reservation this device
  holds, with each path it names, to say which rows are `reserved` (LA-44): a
  reservation is a drop that asked for a Pack and that no `freeze` has
  decided yet (PK-17), so what that read covers is the files of the drops in
  flight on this device, which do not grow with the Library. *(Form: test for
  the reads of the Entries, the materialization records, the Containers and
  the kept totals; prose for what bounds the mappings and the reservations,
  which is what a mapping and a reservation are rather than anything a read
  of the Index can observe, honored by construction.)*

### What the Library comes to

- **LA-39.** The server answers what the whole Library comes to
  (`GET /api/library/totals`), out of the Index and, for the held parcels, a
  stat of each one's file on this device's disk: it reads nothing of
  Storage, and it is refused while the Library is locked, as every route that
  reads the catalog is (DK-2), where `GET /api/library` beside it is not. The
  answer carries:
  - `objects` — how many objects the Library's current state rests on, as
    Storage counts objects, one per name (FM-12, FM-18): each current
    Container once, a one-file Container and a Pack alike (FM-3); the control
    head; and each replica of every live Keyring segment the head stands on
    (KL-14, KL-20). A
    catalog that stands at no committed state counts its Containers alone.
    Journal records behind the head, ordinary checkpoints, and Keyring
    generations a `prune` has yet to dispose of (CK-6) are not counted:
    whether each is still on Storage is something only a listing of Storage
    could say, and this reads none;
  - `files_total` and `files_present` — how many current Entries the Library
    holds at every depth, and how many of them are present on this device
    (EP-10): a folder's two counts in a listing, over the whole Library;
  - `size` — the plaintext bytes of every current Entry together, whether
    this device has it or not, as a folder's `size` counts its own;
  - `mtime` — the newest modification time among every current Entry, as a
    folder's `mtime` is its newest file's, and `null` for a Library holding no
    Entry or where that time is a count of seconds no calendar reaches;
  - `size_on_device` — what the Library takes on this device's disk: the
    plaintext bytes of the `files_present` Entries, by the size each Entry
    records, never a walk or a stat of the mapped folders, together with the
    bytes the held parcels' files take; where the held parcels could not be
    counted, the present Entries' part alone;
  - `held_parcels` — how many parcels this device holds (PK-21) whose file is
    on its disk, and how many bytes those files take there, or `null` where
    they could not be counted, which the server says in its log.

  It is a count and changes nothing: it arms no work and writes nothing, so
  the explorer asks for it again each time what it shows of the Library
  changes. *(Form: test)*

### Filtering the Library

- **LA-40.** The server answers which rows a tree filtered by a name keeps
  (`GET /api/filter?name=…`), out of the Entry Paths in the Index and nothing
  of Storage, over the whole Library. The name is matched against each
  `/`-separated segment of each Entry Path, never across a `/` — the
  segments of `a/b/c.jpg` are `a`, `b` and `c.jpg` — as a substring,
  case-insensitively, both sides normalized by Unicode NFKC first, so
  full-width and half-width forms match each other. A folder is not stored
  but implied by the paths beneath it (EP-2), and it matches where its own
  segment does. Along each Entry Path the answer keeps the shallowest folder
  or file that matches: the contents of a matched folder are not rows of it,
  since the explorer lists them folder by folder as one is opened, and
  neither are the folders above a match, which the explorer derives from
  its path. A name that matches nothing is an empty answer.
  *(Form: test)*
- **LA-41.** The server answers the n most recently deposited books
  (`GET /api/filter?recent=n`), out of the Index and nothing of Storage. A
  book is a folder that directly holds files; a folder holding only folders,
  a series, is none, and the files directly under the Library root count
  together as one book, the root, whose row's path is the empty string. A
  book was deposited at the latest deposit time among the files directly in
  it (FM-15), which a rename or a move carries with each file (FM-16), so
  reorganizing the Library leaves the order as it was. The n newest books
  are taken, two deposited in the same second ordered by their path.
  *(Form: test)*
- **LA-42.** A filter asked with both a name and a count takes the n most
  recent books (LA-41) from within what the name matched (LA-40): the books
  named by a match or under one, so the root, which has no segment, and a
  book holding a matched file but not itself under a match are neither. The
  answer lists the rows in path order, each with its `path`, its `kind`
  (`folder` or `file`), and, on a folder, its `deposited_at`: the time
  LA-41 dates a book by, ISO 8601 in UTC, or `null` where it holds no file
  directly. At most 2,000 rows are answered, the first in path order; the
  answer carries the `total` matched over the whole scan and whether it was
  `truncated`, so the explorer can say how many it is not showing. A filter
  naming neither a name nor a count, an empty name, or a count that is not a
  positive whole number is refused as `400 bad_request`. It is keyed like
  every route (LA-2), refused while the Library is locked, as every route
  that reads the catalog is (DK-2), and changes nothing.
  *(Form: test)*
